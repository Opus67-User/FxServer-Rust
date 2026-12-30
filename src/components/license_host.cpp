#include <StdInc.h>

#include "posix_host.h"

#include <signal.h>
#include <sys/prctl.h>

#include <set>
#include <thread>

using Send = void (*)(void*, const uint8_t*, size_t);
using Activate = bool (*)(void*);

extern "C" bool cfx_escrow_initialize(Activate activate, void* services, const char* key, size_t size,
    const char* settings, size_t length) noexcept;
extern "C" bool cfx_escrow_invoke(const char* data, size_t size, uint8_t* bytes, size_t length,
    Send send, void* state) noexcept;
extern "C" bool cfx_escrow_run(int input, int output) noexcept;

namespace {
constexpr size_t STACK_SIZE = 4 * 1024 * 1024;
constexpr size_t MAX_KEY = 256;
constexpr size_t MAX_SETTINGS = 4096;
constexpr size_t MAX_REQUEST = 8 * 1024 * 1024;
constexpr size_t MAX_FILE = 64 * 1024 * 1024;
constexpr char SERVICES[] = "citizen:server:impl";
constexpr char SERVER[] = "citizen:server:main";
const std::set<std::string> COMPONENTS{
    "net:base", "net:packet", "net:tcp-server", "net:http-server", "citizen:server:instance",
    "citizen:server:net", "citizen:server:state:fivesv", "citizen:resources:core",
    "citizen:resources:metadata:lua", "scripting:server", "citizen:scripting:core",
    "citizen:scripting:lua", "citizen:scripting:mono", "conhost:server", "vfs:core",
    "vfs:impl:server", "pool-sizes-state", "http-client", "svadhesive",
};

std::string read_packet(int input, size_t limit) {
    const auto fill = [input](void* target, size_t size) {
        auto cursor = static_cast<char*>(target);
        while (size) {
            const auto count = read(input, cursor, size);
            if (count < 0 && errno == EINTR) continue;
            if (count <= 0) _exit(0);
            cursor += count;
            size -= count;
        }
    };
    uint32_t size;
    fill(&size, sizeof(size));
    if (size > limit) _exit(1);
    std::string data(size, '\0');
    fill(data.data(), size);
    return data;
}

void append(void* state, const uint8_t* data, size_t size) {
    static_cast<std::string*>(state)->append(reinterpret_cast<const char*>(data), size);
}

std::string invoke(const std::string& request, std::string& bytes) {
    std::string reply;
    const bool done = cfx_escrow_invoke(request.data(), request.size(), reinterpret_cast<uint8_t*>(bytes.data()),
        bytes.size(), append, &reply);
    return done ? reply : std::string();
}

bool activate(void* component) {
    try {
        return static_cast<Component*>(component)->Initialize();
    } catch (...) {
        return false;
    }
}

fwRefContainer<Component> load(char** arguments) {
    set_thread_stack(STACK_SIZE);
    auto loader = ComponentLoader::GetInstance();
    loader->Initialize();
    fwRefContainer<Component> services;
    auto missing = COMPONENTS;
    loader->ForAllComponents([&](fwRefContainer<ComponentData> component) {
        const auto name = component->GetName();
        const auto& instances = component->GetInstances();
        if (name == SERVER && !instances.empty()) {
            throw std::runtime_error("The original game server must not start in the license host");
        }
        if (name == SERVICES && instances.size() == 1) {
            services = instances.front();
            services->SetCommandLine(1, arguments);
        } else if (missing.erase(name)) {
            start_component(*component.GetRef(), 1, arguments);
        }
    });
    if (!services.GetRef()) missing.insert(SERVICES);
    if (!missing.empty()) throw std::runtime_error("Component " + *missing.begin() + " is missing");
    return services;
}

bool authenticate(const fwRefContainer<Component>& services) {
    auto key = read_packet(STDIN_FILENO, MAX_KEY);
    const auto settings = read_packet(STDIN_FILENO, MAX_SETTINGS);
    const bool done = cfx_escrow_initialize(activate, services.GetRef(), key.data(), key.size(),
        settings.data(), settings.size());
    explicit_bzero(key.data(), key.size());
    return done;
}

void serve(int requests) {
    for (;;) {
        const auto request = read_packet(requests, MAX_REQUEST);
        auto bytes = read_packet(requests, MAX_FILE);
        if (!write_packet(requests, invoke(request, bytes)) || !write_packet(requests, bytes)) _exit(0);
    }
}
}

int main(int count, char** arguments) {
    prctl(PR_SET_PDEATHSIG, SIGKILL);
    if (count != 2) return 1;
    const int requests = atoi(arguments[1]);
    const int output = dup(STDOUT_FILENO);
    if (requests < 3 || output < 0 || dup2(STDERR_FILENO, STDOUT_FILENO) < 0) return 1;
    fwRefContainer<Component> services;
    try {
        services = load(arguments);
    } catch (const std::exception& error) {
        write_packet(requests, error.what());
        return 1;
    }
    if (!write_packet(requests, {})) return 1;
    std::string none;
    const auto info = authenticate(services) ? invoke(R"({"op":"info"})", none) : none;
    if (!write_packet(requests, info) || info.empty()) _exit(1);
    std::thread(serve, requests).detach();
    _exit(cfx_escrow_run(STDIN_FILENO, output) ? 0 : 1);
}
