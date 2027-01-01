#include <StdInc.h>

#include "host_output.h"

#include <ComponentLoader.h>

#include <pthread.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <unistd.h>

#include <cstring>
#include <stdexcept>
#include <string>
#include <thread>
#include <vector>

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
constexpr char COMPONENTS[] = R"([
    "net:base", "net:packet", "net:tcp-server", "net:http-server", "citizen:server:instance",
    "citizen:server:net", "citizen:server:state:fivesv", "citizen:resources:core",
    "citizen:resources:metadata:lua", "scripting:server", "citizen:scripting:core",
    "citizen:scripting:lua", "citizen:scripting:mono", "conhost:server", "vfs:core",
    "vfs:impl:server", "pool-sizes-state", "http-client", "citizen:server:impl", "svadhesive"
])";

void transfer_all(bool sending, int pipe, char* data, size_t size) {
    while (size) {
        const auto count = sending ? write(pipe, data, size) : read(pipe, data, size);
        if (count < 0 && errno == EINTR) continue;
        if (count <= 0) throw std::runtime_error("The server closed the connection");
        data += count;
        size -= count;
    }
}

std::string receive(int pipe, size_t limit) {
    uint32_t size;
    transfer_all(false, pipe, reinterpret_cast<char*>(&size), sizeof(size));
    if (size > limit) throw std::runtime_error("A request is too large");
    std::string data(size, '\0');
    transfer_all(false, pipe, data.data(), size);
    return data;
}

void send(int pipe, std::string data) {
    auto size = static_cast<uint32_t>(data.size());
    transfer_all(true, pipe, reinterpret_cast<char*>(&size), sizeof(size));
    transfer_all(true, pipe, data.data(), data.size());
}

void reply(void* target, const uint8_t* data, size_t size) {
    static_cast<std::string*>(target)->assign(reinterpret_cast<const char*>(data), size);
}

bool activate(void* services) {
    return static_cast<Component*>(services)->Initialize();
}

Component* load(int count, char** arguments) {
    pthread_attr_t attributes;
    if (!pthread_getattr_default_np(&attributes)) {
        pthread_attr_setstacksize(&attributes, STACK_SIZE);
        pthread_setattr_default_np(&attributes);
    }
    Component* services = nullptr;
    auto loader = ComponentLoader::GetInstance();
    loader->InitializeWithString({COMPONENTS, sizeof(COMPONENTS) - 1});
    loader->ForAllComponents([&](fwRefContainer<ComponentData> component) {
        for (auto& instance : component->GetInstances()) {
            instance->SetCommandLine(count, arguments);
            if (component->GetName() == SERVICES) {
                services = instance.GetRef();
            } else if (!instance->Initialize()) {
                throw std::runtime_error("Component " + component->GetName() + " did not start");
            }
        }
    });
    if (!services) throw std::runtime_error("The Cfx server services are missing");
    return services;
}

int connect_requests(const std::string& path) {
    sockaddr_un address{};
    address.sun_family = AF_UNIX;
    if (path.size() >= sizeof(address.sun_path)) throw std::runtime_error("The request socket path is too long");
    memcpy(address.sun_path, path.data(), path.size());
    const int requests = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0);
    if (requests < 0 || connect(requests, reinterpret_cast<sockaddr*>(&address), sizeof(address)) < 0) {
        throw std::runtime_error("The request socket is not available");
    }
    return requests;
}

std::string metadata() {
    constexpr char REQUEST[] = R"({"op": "info"})";
    std::string info;
    if (!cfx_escrow_invoke(REQUEST, sizeof(REQUEST) - 1, nullptr, 0, reply, &info)) {
        throw std::runtime_error("The Cfx server metadata is missing");
    }
    return info;
}

void serve(int requests) {
    while (true) {
        const auto request = receive(requests, MAX_REQUEST);
        auto bytes = receive(requests, MAX_FILE);
        std::string answer;
        if (!cfx_escrow_invoke(request.data(), request.size(), reinterpret_cast<uint8_t*>(bytes.data()),
                bytes.size(), reply, &answer)) {
            answer.clear();
        }
        send(requests, std::move(answer));
        send(requests, std::move(bytes));
    }
}
}

int main(int count, char** arguments) {
    const int output = reserve_output();
    if (count < 2 || output < 0) return 1;
    int requests;
    try {
        requests = connect_requests(arguments[1]);
        auto services = load(count, arguments);
        send(output, "Linux");
        auto key = receive(STDIN_FILENO, MAX_KEY);
        const auto settings = receive(STDIN_FILENO, MAX_SETTINGS);
        const bool started = cfx_escrow_initialize(activate, services, key.data(), key.size(),
            settings.data(), settings.size());
        explicit_bzero(key.data(), key.size());
        if (!started) throw std::runtime_error("Cfx initialization failed");
        send(output, metadata());
    } catch (const std::exception& error) {
        send(output, std::string(R"({"error": ")") + error.what() + R"("})");
        return 1;
    }
    std::thread([requests]() {
        try {
            serve(requests);
        } catch (const std::exception&) {
        }
        _exit(0);
    }).detach();
    _exit(cfx_escrow_run(STDIN_FILENO, output) ? 0 : 1);
}
