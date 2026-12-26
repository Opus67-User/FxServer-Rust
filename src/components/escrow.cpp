#include <StdInc.h>

#include <GameServer.h>
#include <ResourceManager.h>
#include <ResourceEventComponent.h>
#include <ClientHttpHandler.h>
#include <KeyedRateLimiter.h>
#include <OptionParser.h>
#include <ResourceFilesComponent.h>
#include <ResourceMetaDataComponent.h>
#include <ServerInstanceBase.h>
#include <ServerLicensingComponent.h>
#include <ServerPerfComponent.h>
#include <UdpInterceptor.h>
#include <packethandlers/HeHostPacketHandler.h>

#include <rapidjson/stringbuffer.h>
#include <rapidjson/writer.h>
#include <condition_variable>
#include <filesystem>

namespace net {
HttpRequest::HttpRequest(int major, int minor, const HeaderString& method, const HeaderString& path,
    const HeaderMap& headers, const PeerAddress& peer)
    : m_httpVersionMajor(major), m_httpVersionMinor(minor), m_requestMethod(method), m_path(path),
      m_remoteAddress(peer), m_headerList(headers) {}

HttpRequest::~HttpRequest() = default;
}

namespace fx {
auto ClientMethodRegistry::GetHandler(const std::string& method)
    -> std::optional<std::variant<THandler<TCallback>, THandler<TCallbackFast>>> {
    auto entry = m_methods.find(method);
    if (entry == m_methods.end()) return std::nullopt;
    return entry->second;
}

struct RegistryMutex final : FarLock::ImplBase {
    std::shared_mutex mutex;
    bool TryLock() override { return mutex.try_lock(); }
    void LockShared() override { mutex.lock_shared(); }
    void UnlockShared() override { mutex.unlock_shared(); }
    void Lock() override { mutex.lock(); }
    void Unlock() override { mutex.unlock(); }
};

FarLock::FarLock() : impl(std::make_unique<RegistryMutex>()) {}
FarLock::~FarLock() = default;
ClientRegistry::ClientRegistry()
    : m_hostNetId(UINT16_MAX), m_clientsBySlotId(MAX_CLIENTS), m_curNetId(1), m_instance(nullptr) {}
void ClientRegistry::AttachToObject(ServerInstanceBase* instance) {
    m_instance = instance;
}

class AdmissionTransport final : public GameServerNetBase {
    [[noreturn]] static void unsupported() {
        throw std::logic_error("The resource host cannot run a game transport");
    }

public:
    int GetClientVersion() override { return 2; }
    void Process() override { unsupported(); }
    void Select(const std::vector<uintptr_t>&, int) override { unsupported(); }
    void GetPeer(int, NetPeerStackBuffer&) override { unsupported(); }
    void ResetPeer(int) override { unsupported(); }
    void SendPacket(int, int, const net::Buffer&, NetPacketType) override { unsupported(); }
    void SendOutOfBand(const net::PeerAddress&, const std::string_view&, bool) override { unsupported(); }
    void CreateUdpHost(const net::PeerAddress&) override { unsupported(); }
    void AddRawInterceptor(const std::function<bool(const uint8_t*, size_t, const net::PeerAddress&)>&) override {
        unsupported();
    }
    TimeoutInfo GatherTimeoutInfo(int) override { unsupported(); }
};

GameServer::GameServer()
    : m_hasSettled(false), m_residualTime(0), m_serverTime(0), m_clientRegistry(nullptr),
      m_instance(nullptr), m_nextHeartbeatTime(0), m_net(new AdmissionTransport()) {}
GameServer::~GameServer() = default;

void GameServer::AttachToObject(ServerInstanceBase* instance) {
    m_instance = instance;
    m_clientRegistry = instance->GetComponent<ClientRegistry>().GetRef();
    m_gamename = std::make_shared<ConVar<GameName>>("gamename", ConVar_ServerInfo, GameName::GTA5);
    m_lastGameName = m_gamename->GetHelper()->GetValue();
    m_hostname = instance->AddVariable<std::string>("sv_hostname", ConVar_ServerInfo, "FXServer-Rust");
    m_listingIpOverride = instance->AddVariable<std::string>("sv_listingIpOverride", ConVar_None, "");
    m_listingHostOverride = instance->AddVariable<std::string>("sv_listingHostOverride", ConVar_None, "");
    m_forceIndirectListing = instance->AddVariable<bool>("sv_forceIndirectListing", ConVar_None, false);
    m_useAccurateSendsVar = instance->AddVariable<bool>("sv_useAccurateSends", ConVar_None, true);
    m_rconPassword = instance->AddVariable<std::string>("rcon_password", ConVar_ReadOnly, "");
    m_playersToken = instance->AddVariable<std::string>("sv_playersToken", ConVar_None, "");
    m_profileDataToken = instance->AddVariable<std::string>("sv_profileDataToken", ConVar_None, "");
    SetComponent(new HandlerMapComponent());
    OnAttached(instance);
    instance->OnInitialConfiguration.Connect([this]() { m_hasSettled = true; }, INT32_MAX);
}

std::string GameServer::GetVariable(const std::string& key) {
    auto var = m_instance->GetComponent<console::Context>()->GetVariableManager()->FindEntryRaw(key);
    return var ? var->GetValue() : std::string();
}

void GameServer::DropClientv(const ClientSharedPtr& client, const std::string&, ClientDropReason, const std::string&) {
    m_clientRegistry->RemoveClient(client);
}

void GameServer::ForceHeartbeatSoon() {}
}

namespace {
using Send = void (*)(void*, const uint8_t*, size_t);
using Activate = bool (*)(void*);
using Registry = fx::ClientMethodRegistry;

struct ScriptLoad {
    bool created = false;
    bool failed = false;
};

thread_local ScriptLoad* loading = nullptr;

void observeScriptLoad(ConsoleChannel, const char* line) {
    if (!loading || !line) return;
    std::string_view text(line);
    if (text.find("Creating script environments for ") != std::string_view::npos) loading->created = true;
    if (text.find("Failed to load script ") != std::string_view::npos ||
        text.find("Error loading script ") != std::string_view::npos ||
        text.find("SCRIPT ERROR:") != std::string_view::npos) loading->failed = true;
}

class Manifest final : public fx::ResourceMetaDataLoader {
    json entries;

public:
    explicit Manifest(const json& values) : entries(values) {}

    std::optional<std::string> LoadMetaData(fx::ResourceMetaDataComponent* component, const std::string&) override {
        for (auto& [key, values] : entries.items()) {
            for (const auto& value : values) component->AddMetaData(key, value.get<std::string>());
        }
        return std::nullopt;
    }
};

struct Response {
    std::mutex mutex;
    std::condition_variable done;
    json value;
    bool complete = false;

    void receive(const json& result) {
        std::lock_guard guard(mutex);
        if (!result.is_null()) {
            value = result;
        } else {
            complete = true;
            done.notify_one();
        }
    }

    json wait() {
        std::unique_lock lock(mutex);
        if (!done.wait_for(lock, std::chrono::seconds(30), [&]() { return complete; })) {
            throw std::runtime_error("Cfx client request timed out");
        }
        return std::move(value);
    }
};

class ResourceHost final : public fx::ServerInstanceBase {
    const std::string root = std::filesystem::current_path().generic_u8string();
    fwRefContainer<fx::GameServer> adapter = new fx::GameServer();
    fwRefContainer<Registry> methods = new Registry();
    fwRefContainer<fx::ClientRegistry> clients = new fx::ClientRegistry();
    fwRefContainer<fx::ResourceManager> manager;
    std::string exportResult;
    bool calling = false;

    json callExport(const json& input) {
        const auto name = input.at("name").get<std::string>();
        const auto method = input.at("method").get<std::string>();
        const auto args = input.at("args").get<std::vector<uint8_t>>();
        auto resource = manager->GetResource(name, false);
        if (!resource.GetRef() || resource->GetState() != fx::ResourceState::Started || calling) return nullptr;
        auto events = manager->GetComponent<fx::ResourceEventManagerComponent>();
        exportResult.clear();
        calling = true;
        try {
            events->TriggerEvent2("__rust_host_call", std::nullopt, name, method,
                std::string(args.begin(), args.end()), input.at("count").get<uint32_t>());
        } catch (...) {
            calling = false;
            throw;
        }
        calling = false;
        if (exportResult.empty()) return nullptr;
        return std::vector<uint8_t>(exportResult.begin(), exportResult.end());
    }

    template<typename T>
    bool attached() {
        auto id = Instance<T>::ms_id;
        return id < 128 && GetInstanceRegistry()->GetInstance(id).GetRef();
    }

    static fwRefContainer<net::HttpRequest> request(const json& input, const std::string& filename = {}) {
        sockaddr_in address{};
        address.sin_family = AF_INET;
        address.sin_addr.s_addr = htonl(input.at("ip").get<uint32_t>());
        address.sin_port = htons(input.at("port").get<uint16_t>());
        net::PeerAddress peer(reinterpret_cast<sockaddr*>(&address), sizeof(address));
        net::HeaderMap headers;
        if (input.contains("token")) {
            headers.emplace("X-CitizenFX-Token", input.at("token").get<std::string>().c_str());
        }
        return new net::HttpRequest(1, 1, filename.empty() ? "POST" : "GET",
            filename.empty() ? "/client" : filename.c_str(), headers, peer);
    }

    json client(const json& input) {
        auto fields = input.at("fields").get<std::map<std::string, std::string>>();
        const auto& method = fields.at("method");
        if (method != "initConnect" && method != "getConfiguration") return nullptr;
        auto handler = methods->GetHandler(method);
        if (!handler) return nullptr;

        auto req = request(input);
        auto response = std::make_shared<Response>();
        if (method == "getConfiguration") {
            if (!clients->GetClientByConnectionToken(input.at("token").get<std::string>())) return nullptr;
            auto& send = std::get<Registry::THandler<Registry::TCallbackFast>>(*handler);
            send(fields, req, [response](const rapidjson::Document& data) {
                rapidjson::StringBuffer buffer;
                rapidjson::Writer<rapidjson::StringBuffer> writer(buffer);
                data.Accept(writer);
                response->receive(json::parse(buffer.GetString(), nullptr, false));
            });
        } else {
            auto& send = std::get<Registry::THandler<Registry::TCallback>>(*handler);
            send(fields, req, [response](const json& data) { response->receive(data); });
        }
        auto result = response->wait();
        if (method == "initConnect" && result.contains("token") && !result.contains("error")) {
            auto approved = clients->GetClientByConnectionToken(result.at("token").get<std::string>());
            if (!approved || approved->GetGuid() != fields.at("guid")) return nullptr;
            return json{{"reply", result}, {"identifiers", approved->GetIdentifiers()}, {"tokens", approved->GetTokens()}};
        }
        return result;
    }

    bool filter(const json& input, uint8_t* bytes, size_t size) {
        if (!clients->GetClientByConnectionToken(input.at("token").get<std::string>())) return false;
        const auto name = input.at("name").get<std::string>();
        const auto file = input.at("file").get<std::string>();
        auto resource = manager->GetResource(name, false);
        if (!resource.GetRef() || resource->GetState() != fx::ResourceState::Started) return false;
        auto req = request(input, "/files/" + name + "/" + file);
        auto files = resource->GetComponent<fx::ResourceFilesComponent>();
        auto filter = files->CreateFilesFilter(file, req);
        if (filter) {
            std::string reason;
            if (filter->ShouldTerminate(&reason)) return false;
            constexpr size_t chunk = 128 * 1024;
            for (size_t offset = 0; offset < size; offset += chunk) {
                filter->Filter(bytes + offset, std::min(chunk, size - offset));
            }
        }
        return true;
    }

    json start(const std::string& name, const json& input) {
        if (manager->GetResource(name, false).GetRef()) return false;
        auto resource = manager->CreateResource(name, {});
        if (!resource.GetRef()) return false;
        auto metadata = resource->GetComponent<fx::ResourceMetaDataComponent>();
        metadata->SetMetaDataLoader(new Manifest(input.at("metadata")));
        std::string error;
        const auto& entries = input.at("metadata");
        const bool scripts = entries.contains("server_script") || entries.contains("shared_script");
        ScriptLoad status;
        bool started = false;
        if (resource->LoadFrom(root + "/assets/" + input.at("folder").get<std::string>(), &error)) {
            loading = &status;
            try {
                started = resource->Start() && resource->GetState() == fx::ResourceState::Started;
            } catch (...) {
                loading = nullptr;
                manager->RemoveResource(resource);
                throw;
            }
            loading = nullptr;
        }
        if (started && (!scripts || (status.created && !status.failed))) return true;
        if (started) resource->Stop();
        manager->RemoveResource(resource);
        if (started) return json{{"error", status.failed ? "script" : "runtime"}};
        return false;
    }

public:
    const std::string& GetRootPath() override { return root; }

    bool initialize(Activate activate, void* services, const std::string& key, const json& settings) {
        se::ScopedPrincipal principal(se::Principal{"system.console"});
        auto parent = console::GetDefaultContext();
        fwRefContainer<console::Context> context;
        console::CreateContext(parent, &context);
        if (!context.GetRef()) return false;
        SetComponent(context);
        SetComponent(new fx::OptionParser());
        parent->ExecuteSingleCommandDirect(ProgramArguments{"set", "gamename", "gta5"});
        auto set = [&](const std::string& name, const std::string& value) {
            context->ExecuteSingleCommandDirect(ProgramArguments{"set", name, value});
        };
        set("gamename", "gta5");
        set("sv_registerMulticastDns", "false");
        set("sv_licenseKey", key);
        set("sv_lan", "false");
        set("sv_maxClients", std::to_string(settings.at("capacity").get<unsigned>()));
        set("sv_enforceGameBuild", settings.at("build").get<std::string>());
        set("sv_pureLevel", settings.at("pure").get<std::string>());
        set("sv_scriptHookAllowed", settings.at("scriptHook").get<std::string>());
        set("sv_enhancedHostSupport", settings.at("hostSupport").get<std::string>());
        set("sv_authMinTrust", settings.at("minTrust").get<std::string>());
        set("sv_authMaxVariance", settings.at("maxVariance").get<std::string>());
        set("sv_enforceSteamAuth", settings.at("steam").get<std::string>());
        set("onesync", settings.at("onesync").get<std::string>());
        set("onesync_population", settings.at("population").get<bool>() ? "true" : "false");
        SetComponent(clients);
        SetComponent(adapter);
        SetComponent(new fx::ServerPerfComponent());
        SetComponent(new fx::UdpInterceptor());
        SetComponent(new fx::ServerDecorators::HostVoteCount());
        SetComponent(new fx::PeerAddressRateLimiterStore(context.GetRef()));
        SetComponent(methods);

        auto& create = fx::ServerInstanceBase::OnServerCreate;
        auto ownsGame = [this](fx::ServerInstanceBase* instance) {
            return instance == this && GetComponent<fx::GameServer>().GetRef() == adapter.GetRef();
        };
        auto enable = create.Connect([&](fx::ServerInstanceBase* instance) {
            return ownsGame(instance) && activate(services);
        }, 1);
        auto beforeResources = create.Connect(ownsGame, 2);
        auto afterResources = create.Connect([&](fx::ServerInstanceBase* instance) {
            return ownsGame(instance) && attached<fx::ResourceManager>();
        }, 55);
        bool success = create(this);
        create.Disconnect(afterResources);
        create.Disconnect(beforeResources);
        create.Disconnect(enable);
        if (!success || !ownsGame(this) || !attached<ServerLicensingComponent>() ||
            !attached<fx::ResourceManager>() || !OnInitialConfiguration()) return false;
        manager = GetComponent<fx::ResourceManager>();
        manager->MakeCurrent();
        auto variables = context->GetVariableManager();
        for (const char* name : {"sv_licenseKey", "sv_licenseKeyToken"}) {
            variables->AddEntryFlags(name, ConVar_ScriptRestricted);
            if (!(variables->GetEntryFlags(name) & ConVar_ScriptRestricted)) return false;
        }
        console::CoreAddPrintListener(observeScriptLoad);
        auto events = manager->GetComponent<fx::ResourceEventManagerComponent>();
        events->OnTriggerEvent.Connect([this](const std::string& event, const std::string& payload, const std::string&, bool*) {
            if (calling && event == "__rust_host_return" && payload.size() <= 1024 * 1024 && exportResult.empty()) {
                exportResult = payload;
            }
        });
        return adapter->HasSettled() && methods->GetHandler("initConnect") && methods->GetHandler("getConfiguration");
    }

    json invoke(const json& input, uint8_t* bytes, size_t length) {
        const auto op = input.at("op").get<std::string>();
        if (op == "export") return callExport(input);
        if (op == "tick") {
            manager->Tick();
            return true;
        }
        if (op == "info") {
            json vars = json::object();
            auto context = GetComponent<console::Context>();
            context->GetVariableManager()->ForAllVariables([&](const std::string& name, int flags, const auto& var) {
                if ((flags & ConVar_ServerInfo) && (name == "sv_licenseKeyToken" || name == "sv_serverId")) {
                    vars[name] = var->GetValue();
                }
            });
            auto licensing = GetComponent<ServerLicensingComponent>();
            vars["nucleusToken"] = licensing->GetNucleusToken();
            vars["listingToken"] = licensing->GetListingToken();
            return vars;
        }
        if (op == "client") return client(input);
        if (op == "filter") return filter(input, bytes, length);
        if (op == "release") {
            auto client = clients->GetClientByConnectionToken(input.at("token").get<std::string>());
            if (client) clients->RemoveClient(client);
            return true;
        }
        const auto name = input.at("name").get<std::string>();
        if (op == "start") return start(name, input);
        if (op == "stop") {
            auto resource = manager->GetResource(name, false);
            if (!resource.GetRef()) return true;
            if (!resource->Stop()) return false;
            manager->RemoveResource(resource);
            return true;
        }
        return nullptr;
    }
};

ResourceHost* host = nullptr;
}

extern "C" __declspec(dllexport) bool cfx_escrow_initialize(Activate activate, void* services,
    const char* key, size_t size, const char* settings, size_t length) noexcept {
    if (host || !activate || !services || !key || size == 0 || !settings) return false;
    try {
        host = new ResourceHost();
        host->AddRef();
        std::string secret(key, size);
        bool ok = host->initialize(activate, services, secret, json::parse(settings, settings + length));
        SecureZeroMemory(secret.data(), secret.size());
        return ok;
    } catch (...) {
        return false;
    }
}

extern "C" __declspec(dllexport) bool cfx_escrow_invoke(const char* data, size_t size,
    uint8_t* bytes, size_t length, Send send, void* state) noexcept {
    if (!host || !data || !send || (length && !bytes)) return false;
    try {
        const auto output = host->invoke(json::parse(data, data + size), bytes, length).dump();
        send(state, reinterpret_cast<const uint8_t*>(output.data()), output.size());
        return true;
    } catch (...) {
        return false;
    }
}
