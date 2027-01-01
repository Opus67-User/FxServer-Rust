#include <StdInc.h>

#include <CoreConsole.h>
#include <ResourceManager.h>
#include <ResourceEventComponent.h>
#include <ResourceMetaDataComponent.h>
#include <ResourceScriptingComponent.h>
#include <ScriptEngine.h>
#include <fxScriptBuffer.h>

#ifndef _WIN32
#include <dlfcn.h>
#include <sys/types.h>
#include <unistd.h>
#endif

#include <array>
#include <atomic>
#include <condition_variable>
#include <deque>
#include <memory>
#include <mutex>
#include <optional>
#include <set>
#include <thread>

#ifdef _WIN32
using Pipe = HANDLE;

static size_t receive_some(Pipe pipe, void* target, size_t size) {
    DWORD count = 0;
    return ReadFile(pipe, target, static_cast<DWORD>(size), &count, nullptr) ? count : 0;
}

static size_t send_some(Pipe pipe, const void* source, size_t size) {
    DWORD count = 0;
    return WriteFile(pipe, source, static_cast<DWORD>(size), &count, nullptr) ? count : 0;
}

extern "C" result_t fxCreateObjectInstance(const guid_t& clsid, const guid_t& iid, void** object) {
    static const auto create = reinterpret_cast<decltype(&fxCreateObjectInstance)>(
        GetProcAddress(GetModuleHandleW(L"CoreRT.dll"), "CoreFxCreateObjectInstance"));
    return create ? create(clsid, iid, object) : FX_E_NOINTERFACE;
}
#else
using Pipe = int;

template<typename Call>
static size_t transfer(Call call) {
    ssize_t count;
    do count = call();
    while (count < 0 && errno == EINTR);
    return count > 0 ? static_cast<size_t>(count) : 0;
}

static size_t receive_some(Pipe pipe, void* target, size_t size) {
    return transfer([=]() { return read(pipe, target, size); });
}

static size_t send_some(Pipe pipe, const void* source, size_t size) {
    return transfer([=]() { return write(pipe, source, size); });
}

[[noreturn]] static void ExitProcess(int code) {
    _exit(code);
}

extern "C" result_t CoreFxCreateObjectInstance(const guid_t& clsid, const guid_t& iid, void** object);

extern "C" result_t fxCreateObjectInstance(const guid_t& clsid, const guid_t& iid, void** object) {
    return CoreFxCreateObjectInstance(clsid, iid, object);
}
#endif

namespace {
constexpr uint32_t MISSING = UINT32_MAX;
constexpr uint32_t MAX_FRAME = 64 * 1024 * 1024;
constexpr auto FOREIGN_THREAD_LIMIT = std::chrono::seconds(5);

#ifdef _WIN32
constexpr auto SPIN = std::chrono::microseconds(50);
constexpr auto YIELD = std::chrono::milliseconds(2);
constexpr size_t CAPACITY = 64 * 1024;

struct Ring {
    alignas(64) std::atomic<uint64_t> written;
    alignas(64) std::atomic<uint64_t> read;
    alignas(64) std::atomic<uint32_t> waiting;
    alignas(64) char data[CAPACITY];
};

static_assert(sizeof(Ring) == 192 + CAPACITY && std::atomic<uint64_t>::is_always_lock_free);

class Channel {
    Ring& incoming;
    Ring& outgoing;
    const HANDLE wake;
    const HANDLE wakePeer;
    const bool spins = std::thread::hardware_concurrency() > 1;
    uint64_t received = 0;
    uint64_t sent = 0;

    static size_t checked(uint64_t size) {
        if (size > CAPACITY) ExitProcess(1);
        return static_cast<size_t>(size);
    }

    size_t available() const {
        return checked(incoming.written.load() - received);
    }

    size_t wait(bool busy) {
        auto size = available();
        if (!size && busy && spins) {
            const auto limit = std::chrono::steady_clock::now() + SPIN;
            while (!size && std::chrono::steady_clock::now() < limit) {
                for (int check = 0; check < 32 && !(size = available()); check++) _mm_pause();
            }
        }
        while (!size) {
            incoming.waiting = 1;
            size = available();
            if (!size) {
                if (WaitForSingleObject(wake, INFINITE) != WAIT_OBJECT_0) ExitProcess(1);
                size = available();
            }
        }
        incoming.waiting.store(0, std::memory_order_relaxed);
        return size;
    }

    size_t space() const {
        for (auto start = std::chrono::steady_clock::now();;) {
            const auto used = checked(sent - outgoing.read.load());
            if (used < CAPACITY) return CAPACITY - used;
            Sleep(std::chrono::steady_clock::now() - start < YIELD ? 0 : 1);
        }
    }

public:
    Channel(Ring* rings, HANDLE own, HANDLE peer)
        : incoming(rings[0]), outgoing(rings[1]), wake(own), wakePeer(peer) {}

    void read(char* target, size_t size, bool busy) {
        while (size) {
            const auto offset = received % CAPACITY;
            const auto count = std::min({size, wait(busy), static_cast<size_t>(CAPACITY - offset)});
            memcpy(target, incoming.data + offset, count);
            received += count;
            incoming.read.store(received, std::memory_order_release);
            target += count;
            size -= count;
        }
    }

    void write(const char* source, size_t size) {
        while (size) {
            const auto offset = sent % CAPACITY;
            const auto count = std::min({size, space(), static_cast<size_t>(CAPACITY - offset)});
            memcpy(outgoing.data + offset, source, count);
            sent += count;
            outgoing.written = sent;
            if (outgoing.waiting && outgoing.waiting.exchange(0)) SetEvent(wakePeer);
            source += count;
            size -= count;
        }
    }
};
#else
class Channel {
public:
    void read(char*, size_t, bool) {}
    void write(const char*, size_t) {}
};
#endif

struct Output {
    std::string data;

    explicit Output(char kind) : data(sizeof(uint32_t), '\0') {
        data.push_back(kind);
    }

    template<typename T>
    Output& number(T value) {
        data.append(reinterpret_cast<const char*>(&value), sizeof(value));
        return *this;
    }

    Output& bytes(std::string_view value) {
        number(static_cast<uint32_t>(value.size()));
        data.append(value);
        return *this;
    }

    Output& nullable(const char* value, size_t size) {
        if (!value) return number(MISSING);
        return bytes({value, size});
    }
};

struct Input {
    std::string data;
    size_t position = 0;

    std::string_view take(size_t size) {
        if (size > data.size() - position) throw std::runtime_error("truncated script host message");
        std::string_view value(data.data() + position, size);
        position += size;
        return value;
    }

    template<typename T>
    T number() {
        T value;
        memcpy(&value, take(sizeof(T)).data(), sizeof(T));
        return value;
    }

    std::string bytes() {
        return std::string(take(number<uint32_t>()));
    }

    std::optional<std::string> nullable() {
        const auto size = number<uint32_t>();
        if (size == MISSING) return std::nullopt;
        return std::string(take(size));
    }
};

class Host;
Host* host = nullptr;

class RemoteRuntime final : public fx::OMClass<RemoteRuntime, IScriptRuntime, IScriptRefRuntime> {
    std::string name;
    int32_t instance;
    void* parent = nullptr;

    std::string reference(int32_t id) const {
        return name + ":" + std::to_string(instance) + ":" + std::to_string(id);
    }

public:
    RemoteRuntime(const std::string& resource, int32_t id) : name(resource), instance(id) {}
    NS_DECL_ISCRIPTRUNTIME;
    NS_DECL_ISCRIPTREFRUNTIME;
};

class Manifest final : public fx::ResourceMetaDataLoader {
    std::vector<std::pair<std::string, std::string>> entries;

public:
    explicit Manifest(std::vector<std::pair<std::string, std::string>> values) : entries(std::move(values)) {}

    std::optional<std::string> LoadMetaData(fx::ResourceMetaDataComponent* component, const std::string&) override {
        for (const auto& [key, value] : entries) component->AddMetaData(key, value);
        return std::nullopt;
    }
};

thread_local bool* scriptsCreated = nullptr;

struct ForeignCall {
    std::function<void()> run;
    std::exception_ptr error;
    bool done = false;
};

class Host {
    const Pipe input;
    const Pipe output;
    const bool protectedFiles;
    const std::thread::id owner = std::this_thread::get_id();
    std::unique_ptr<Channel> channel;
    std::mutex writing;
    std::mutex queueing;
    std::condition_variable finished;
    std::deque<std::shared_ptr<ForeignCall>> queued;
    fwRefContainer<fx::ResourceManager> manager;
    std::map<std::string, std::set<int32_t>> remotes;
    std::set<int32_t> announced;
    std::string starting;
    std::deque<std::string> results;
    bool delivering = false;

    void receive(void* target, size_t size, bool busy) {
        if (channel) return channel->read(static_cast<char*>(target), size, busy);
        auto cursor = static_cast<char*>(target);
        while (size) {
            const auto count = receive_some(input, cursor, size);
            if (!count) ExitProcess(0);
            cursor += count;
            size -= count;
        }
    }

    Input receive(bool busy) {
        uint32_t size;
        receive(&size, sizeof(size), busy);
        if (!size || size > MAX_FRAME) ExitProcess(1);
        Input message;
        message.data.resize(size);
        receive(message.data.data(), size, true);
        return message;
    }

#ifdef _WIN32
    void share(Input& message) {
        const auto section = reinterpret_cast<HANDLE>(message.number<uint64_t>());
        const auto wake = reinterpret_cast<HANDLE>(message.number<uint64_t>());
        const auto wakePeer = reinterpret_cast<HANDLE>(message.number<uint64_t>());
        const auto rings = static_cast<Ring*>(MapViewOfFile(section, FILE_MAP_WRITE, 0, 0, 2 * sizeof(Ring)));
        if (!rings) ExitProcess(1);
        CloseHandle(section);
        std::thread([pipe = input]() {
            char byte;
            DWORD count;
            ReadFile(pipe, &byte, 1, &count, nullptr);
            TerminateProcess(GetCurrentProcess(), 0);
        }).detach();
        std::lock_guard guard(writing);
        transmit(Output('r'));
        channel = std::make_unique<Channel>(rings, wake, wakePeer);
    }
#endif

    void transmit(Output message) {
        const auto size = static_cast<uint32_t>(message.data.size() - sizeof(uint32_t));
        memcpy(message.data.data(), &size, sizeof(size));
        if (channel) return channel->write(message.data.data(), message.data.size());
        const char* cursor = message.data.data();
        size_t left = message.data.size();
        while (left) {
            const auto count = send_some(output, cursor, left);
            if (!count) ExitProcess(0);
            cursor += count;
            left -= count;
        }
    }

    void attach(const fwRefContainer<fx::Resource>& resource, int32_t instance) {
        fx::OMPtr<IScriptRuntime> runtime;
        fx::MakeNew<RemoteRuntime>(resource->GetName(), instance).As(&runtime);
        runtime->SetParentObject(resource.GetRef());
        resource->GetComponent<fx::ResourceScriptingComponent>()->AddRuntime(runtime);
    }

    void remote(Input& message) {
        const auto name = message.bytes();
        const auto instance = message.number<int32_t>();
        auto resource = manager->GetResource(name, false);
        if (!resource.GetRef()) resource = manager->CreateResource(name, {});
        if (remotes[name].insert(instance).second) attach(resource, instance);
    }

    void library(Input& message) {
        const auto name = message.bytes();
        const auto root = message.bytes();
        auto resource = manager->GetResource(name, false);
        if (!resource.GetRef()) resource = manager->CreateResource(name, {});
        if (!resource->GetPath().empty()) return;
        std::string error;
        resource->GetComponent<fx::ResourceMetaDataComponent>()->SetMetaDataLoader(new Manifest({}));
        resource->LoadFrom(root, &error);
    }

    void start(Input& message) {
        const auto name = message.bytes();
        const bool scripts = message.number<uint8_t>();
        const auto root = message.bytes();
        std::vector<std::pair<std::string, std::string>> entries(message.number<uint32_t>());
        for (auto& [key, value] : entries) {
            key = message.bytes();
            value = message.bytes();
        }
        if (auto previous = manager->GetResource(name, false); previous.GetRef()) manager->RemoveResource(previous);
        auto resource = manager->CreateResource(name, {});
        resource->GetComponent<fx::ResourceMetaDataComponent>()->SetMetaDataLoader(new Manifest(std::move(entries)));
        resource->GetComponent<fx::ResourceEventComponent>()->OnTriggerEvent.Connect(
            [this](const std::string&, const std::string&, const std::string&, bool*) { return delivering; }, INT32_MIN);
        for (const auto instance : remotes[name]) attach(resource, instance);
        std::string error;
        const auto previous = std::exchange(starting, name);
        const bool nested = std::exchange(delivering, false);
        bool created = false;
        auto outer = std::exchange(scriptsCreated, &created);
        bool started = resource->LoadFrom(root, &error) && resource->Start() &&
            resource->GetState() == fx::ResourceState::Started;
        scriptsCreated = outer;
        if (started && scripts && !created) {
            started = false;
            error = "The script runtime did not start";
            resource->Stop();
        }
        delivering = nested;
        starting = previous;
        if (!started) manager->RemoveResource(resource);
        send(Output('r').number<uint8_t>(started).bytes(error));
    }

    void stop(Input& message) {
        const auto name = message.bytes();
        if (auto resource = manager->GetResource(name, false); resource.GetRef()) {
            const bool nested = std::exchange(delivering, false);
            manager->RemoveResource(resource);
            delivering = nested;
        }
        remotes.erase(name);
        send(Output('r'));
    }

    void event(Input& message) {
        const auto name = message.bytes();
        const auto event = message.bytes();
        const auto payload = message.bytes();
        const auto source = message.bytes();
        if (auto resource = manager->GetResource(name, false); resource.GetRef()) {
            bool canceled = false;
            const bool previous = std::exchange(delivering, true);
            resource->GetComponent<fx::ResourceEventComponent>()->HandleTriggerEvent(event, payload, source, &canceled);
            delivering = previous;
        }
        send(Output('r'));
    }

    fx::OMPtr<IScriptRefRuntime> locate(const std::string& name, int32_t instance) {
        fx::OMPtr<IScriptRefRuntime> result;
        if (auto resource = manager->GetResource(name, false); resource.GetRef()) {
            auto runtime = resource->GetComponent<fx::ResourceScriptingComponent>()->GetRuntimeById(instance);
            if (runtime.GetRef()) runtime.As(&result);
        }
        return result;
    }

    void reference(char kind, Input& message) {
        const auto name = message.bytes();
        const auto instance = message.number<int32_t>();
        const auto id = message.number<int32_t>();
        auto runtime = locate(name, instance);
        if (kind == 'D') {
            int32_t copy;
            if (runtime.GetRef()) runtime->DuplicateRef(id, &copy);
        } else if (kind == 'R') {
            if (runtime.GetRef()) runtime->RemoveRef(id);
        } else {
            auto args = message.bytes();
            fx::OMPtr<IScriptBuffer> buffer;
            const bool success = runtime.GetRef() &&
                FX_SUCCEEDED(runtime->CallRef(id, args.data(), static_cast<uint32_t>(args.size()), buffer.GetAddressOf()));
            Output reply('r');
            if (success && buffer.GetRef()) reply.nullable(buffer->GetBytes(), buffer->GetLength());
            else reply.number(MISSING);
            send(std::move(reply));
        }
    }

    void drain() {
        for (;;) {
            std::shared_ptr<ForeignCall> call;
            {
                std::lock_guard guard(queueing);
                if (queued.empty()) return;
                call = queued.front();
                queued.pop_front();
            }
            try {
                call->run();
            } catch (...) {
                call->error = std::current_exception();
            }
            {
                std::lock_guard guard(queueing);
                call->done = true;
            }
            finished.notify_all();
        }
    }

    void dispatch(char kind, Input& message) {
        switch (kind) {
#ifdef _WIN32
        case 'M': return share(message);
#endif
        case 'P': return remote(message);
        case 'F': return library(message);
        case 'S': return start(message);
        case 'X': return stop(message);
        case 'E': return event(message);
        case 'C':
        case 'D':
        case 'R': return reference(kind, message);
        case 'T':
            results.clear();
            drain();
            manager->Tick();
            drain();
            send(Output('r'));
            return;
        default: ExitProcess(1);
        }
    }

    const std::string& keep(std::string value) {
        if (results.size() >= 256) results.pop_front();
        return results.emplace_back(std::move(value));
    }

    using Results = std::array<uintptr_t, 3>;

    Results native(uint64_t hash, const std::string& types, char result, const std::string& resource,
        const uintptr_t* args) {
        announce();
        Output call('N');
        call.bytes(resource).number(hash);
        for (size_t index = 0; index < types.size(); index++) {
            const auto text = reinterpret_cast<const char*>(args[index]);
            switch (types[index]) {
            case 's': call.nullable(text, text ? strlen(text) : 0); break;
            case 'b': {
                const auto length = static_cast<int32_t>(args[index + 1]);
                call.nullable(text, !text ? 0 : length < 0 ? strlen(text) : length);
                break;
            }
            case 'p':
                call.number<uint8_t>(text != nullptr).number(text ? *reinterpret_cast<const uint32_t*>(text) : 0);
                break;
            default: call.number<uint64_t>(args[index]);
            }
        }
        send(std::move(call));
        auto reply = wait();
        if (!reply.number<uint8_t>()) throw std::runtime_error(keep(reply.bytes()));
        std::vector<uint32_t*> pointers;
        for (size_t index = 0; index < types.size(); index++) {
            if (types[index] == 'p' && args[index]) pointers.push_back(reinterpret_cast<uint32_t*>(args[index]));
        }
        Results results{};
        switch (result) {
        case 'v': break;
        case '3':
            for (size_t axis = 0; axis < 3; axis++) results[axis] = reply.number<uint32_t>();
            break;
        case 's':
        case 'o': {
            auto value = reply.nullable();
            const auto size = value ? value->size() : 0;
            results[0] = value ? reinterpret_cast<uintptr_t>(keep(std::move(*value)).data()) : 0;
            results[1] = size;
            break;
        }
        default: results[0] = reply.number<uint64_t>();
        }
        for (auto pointer : pointers) *pointer = reply.number<uint32_t>();
        return results;
    }

    Results invoke(uint64_t hash, const std::string& types, char result, const uintptr_t* args) {
        const auto resource = caller();
        if (std::this_thread::get_id() == owner) return native(hash, types, result, resource, args);
        auto copy = std::make_shared<std::array<uintptr_t, fx::ScriptContext::MaxArguments>>();
        std::copy_n(args, copy->size(), copy->begin());
        auto answer = std::make_shared<Results>();
        synchronize([=, this_ = this]() { *answer = this_->native(hash, types, result, resource, copy->data()); });
        return *answer;
    }

    static const char* ownFile(const fx::TNativeHandler& load, const uintptr_t* args) {
        fx::ScriptContextBuffer context;
        context.Push(args[0]);
        context.Push(args[1]);
        load(context);
        return context.GetResult<const char*>();
    }

    void bind(Input& message) {
        const auto subscribe = HashString("REGISTER_RESOURCE_AS_EVENT_HANDLER");
        const auto loadFile = HashString("LOAD_RESOURCE_FILE");
        for (auto count = message.number<uint32_t>(); count; count--) {
            const auto hash = message.number<uint64_t>();
            const auto types = message.bytes();
            const auto result = message.number<char>();
            fx::TNativeHandler original;
            if (hash == subscribe) original = fx::ScriptEngine::GetNativeHandler(hash);
            fx::TNativeHandler load;
            if (protectedFiles && hash == loadFile) load = fx::ScriptEngine::GetNativeHandler(hash);
            fx::ScriptEngine::RegisterNativeHandler(hash, [=, this_ = this](fx::ScriptContext& context) {
#ifndef _WIN32
                if (std::this_thread::get_id() != this_->owner) this_->adopt();
#endif
                if (original) original(context);
                const auto args = static_cast<const uintptr_t*>(context.GetArgumentBuffer());
                if (load && args[0] && args[1]) {
                    if (const auto text = ownFile(load, args)) return context.SetResult(text);
                }
                const auto results = this_->invoke(hash, types, result, args);
                switch (result) {
                case 'v': return;
                case '3': return context.SetResult(results);
                case 'o': return context.SetResult(std::array<uintptr_t, 2>{results[0], results[1]});
                default: context.SetResult(results[0]);
                }
            });
        }
    }

public:
    Host(Pipe from, Pipe to, fwRefContainer<fx::ResourceManager> resources)
        : input(from), output(to), protectedFiles(resources.GetRef() != nullptr), manager(resources) {}

    void adopt() {
        if (manager.GetRef()) manager->MakeCurrent();
    }

    void announce() {
        if (std::this_thread::get_id() != owner) return;
        fx::OMPtr<IScriptRuntime> runtime;
        if (FX_FAILED(fx::GetCurrentScriptRuntime(&runtime)) || !runtime.GetRef()) return;
        const auto resource = static_cast<fx::Resource*>(runtime->GetParentObject());
        const auto instance = runtime->GetInstanceId();
        if (!resource || !announced.insert(instance).second) return;
        send(Output('i').bytes(resource->GetName()).number(instance));
    }

    std::string caller() const {
        if (std::this_thread::get_id() != owner) return {};
        fx::OMPtr<IScriptRuntime> runtime;
        if (FX_SUCCEEDED(fx::GetCurrentScriptRuntime(&runtime)) && runtime.GetRef()) {
            if (auto resource = static_cast<fx::Resource*>(runtime->GetParentObject())) return resource->GetName();
        }
        return starting;
    }

    void synchronize(std::function<void()> run) {
        if (std::this_thread::get_id() == owner) return run();
        auto call = std::make_shared<ForeignCall>();
        call->run = std::move(run);
        std::unique_lock lock(queueing);
        queued.push_back(call);
        if (!finished.wait_for(lock, FOREIGN_THREAD_LIMIT, [&]() { return call->done; })) {
            const auto waiting = std::find(queued.begin(), queued.end(), call);
            if (waiting != queued.end()) {
                queued.erase(waiting);
                throw std::runtime_error("The server thread did not handle a call from another thread in time");
            }
            finished.wait(lock, [&]() { return call->done; });
        }
        if (call->error) std::rethrow_exception(call->error);
    }

    void send(Output message) {
        std::lock_guard guard(writing);
        transmit(std::move(message));
    }

    Input wait() {
        for (bool busy = true;;) {
            auto message = receive(busy);
            const auto kind = message.number<char>();
            if (kind == 'r') return message;
            dispatch(kind, message);
            busy = kind != 'T';
        }
    }

    void run() {
        if (!manager.GetRef()) manager = fx::CreateResourceManager();
        manager->MakeCurrent();
        auto natives = receive(false);
        bind(natives);
#ifdef _WIN32
        send(Output('r').number<uint32_t>(GetCurrentProcessId()));
#else
        send(Output('r').number<uint32_t>(getpid()));
#endif
        wait();
    }
};

result_t RemoteRuntime::Create(IScriptHost*) { return FX_S_OK; }
result_t RemoteRuntime::Destroy() { return FX_S_OK; }
void* RemoteRuntime::GetParentObject() { return parent; }
void RemoteRuntime::SetParentObject(void* value) { parent = value; }
int32_t RemoteRuntime::GetInstanceId() { return instance; }

result_t RemoteRuntime::CallRef(int32_t id, char* args, uint32_t size, IScriptBuffer** result) {
    *result = nullptr;
    const auto call = Output('c').bytes(host->caller()).bytes(reference(id)).bytes({args, size});
    auto value = std::make_shared<std::optional<std::string>>();
    try {
        host->synchronize([=]() {
            host->announce();
            host->send(call);
            *value = host->wait().nullable();
        });
    } catch (const std::exception&) {
        return FX_E_INVALIDARG;
    }
    if (!*value) return FX_E_INVALIDARG;
    return fx::MemoryScriptBuffer::Make((*value)->data(), static_cast<uint32_t>((*value)->size())).CopyTo(result);
}

result_t RemoteRuntime::DuplicateRef(int32_t id, int32_t* copy) {
    *copy = id;
    host->send(Output('d').bytes(reference(id)));
    return FX_S_OK;
}

result_t RemoteRuntime::RemoveRef(int32_t id) {
    host->send(Output('x').bytes(reference(id)));
    return FX_S_OK;
}

void print(ConsoleChannel channel, const char* text) {
    if (scriptsCreated && text && std::string_view(text).find("Creating script environments for ") != std::string_view::npos) {
        *scriptsCreated = true;
    }
    if (host && text) host->send(Output('L').bytes(channel).bytes(text));
}
}

#ifdef _WIN32
BOOL WINAPI DllMain(HINSTANCE, DWORD reason, LPVOID) {
    if (reason == DLL_THREAD_ATTACH && host) host->adopt();
    return TRUE;
}
#endif

bool run_scripts(Pipe input, Pipe output, fwRefContainer<fx::ResourceManager> resources) noexcept {
    try {
        host = new Host(input, output, resources);
        console::CoreAddPrintListener(print);
        host->run();
        return true;
    } catch (...) {
        return false;
    }
}

#ifdef _WIN32
extern "C" __declspec(dllexport) bool cfx_csharp_run(HANDLE input, HANDLE output) noexcept {
    return run_scripts(input, output, {});
}
#endif
