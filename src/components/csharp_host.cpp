#include <StdInc.h>

#include <ComponentLoader.h>
#include <ResourceManager.h>

#include <pthread.h>
#include <unistd.h>

#include <cstring>
#include <stdexcept>
#include <string>

bool run_scripts(int input, int output, fwRefContainer<fx::ResourceManager> resources) noexcept;

namespace {
constexpr size_t STACK_SIZE = 4 * 1024 * 1024;
constexpr char COMPONENTS[] = R"([
    "net:base", "net:packet", "net:tcp-server", "http-client", "vfs:core", "vfs:impl:server",
    "citizen:resources:core", "citizen:resources:metadata:lua", "citizen:server:instance",
    "scripting:server", "conhost:server", "citizen:scripting:core", "citizen:scripting:mono",
    "citizen:scripting:mono-v2"
])";

bool report(int output, const std::string& reason) {
    std::string packet(sizeof(uint32_t), '\0');
    const auto size = static_cast<uint32_t>(reason.size());
    memcpy(packet.data(), &size, sizeof(size));
    packet += reason;
    return write(output, packet.data(), packet.size()) == static_cast<ssize_t>(packet.size());
}

void load(int count, char** arguments) {
    pthread_attr_t attributes;
    if (!pthread_getattr_default_np(&attributes)) {
        pthread_attr_setstacksize(&attributes, STACK_SIZE);
        pthread_setattr_default_np(&attributes);
    }
    auto loader = ComponentLoader::GetInstance();
    loader->InitializeWithString({COMPONENTS, sizeof(COMPONENTS) - 1});
    loader->ForAllComponents([&](fwRefContainer<ComponentData> component) {
        for (auto& instance : component->GetInstances()) {
            instance->SetCommandLine(count, arguments);
            if (!instance->Initialize()) {
                throw std::runtime_error("Component " + component->GetName() + " did not start");
            }
        }
    });
}
}

int main(int count, char** arguments) {
    const int output = dup(STDOUT_FILENO);
    if (output < 0 || dup2(STDERR_FILENO, STDOUT_FILENO) < 0) return 1;
    try {
        load(count, arguments);
    } catch (const std::exception& error) {
        report(output, error.what());
        return 1;
    }
    if (!report(output, {})) return 1;
    _exit(run_scripts(STDIN_FILENO, output, {}) ? 0 : 1);
}
