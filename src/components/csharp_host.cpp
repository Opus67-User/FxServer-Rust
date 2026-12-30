#include <StdInc.h>

#include <ResourceManager.h>

#include "posix_host.h"

bool run_scripts(int input, int output, fwRefContainer<fx::ResourceManager> resources) noexcept;

namespace {
constexpr size_t STACK_SIZE = 4 * 1024 * 1024;
constexpr char COMPONENTS[] = R"([
    "net:base", "net:packet", "net:tcp-server", "http-client", "vfs:core", "vfs:impl:server",
    "citizen:resources:core", "citizen:resources:metadata:lua", "citizen:server:instance",
    "scripting:server", "conhost:server", "citizen:scripting:core", "citizen:scripting:mono",
    "citizen:scripting:mono-v2"
])";

void load(int count, char** arguments) {
    set_thread_stack(STACK_SIZE);
    auto loader = ComponentLoader::GetInstance();
    loader->InitializeWithString({COMPONENTS, sizeof(COMPONENTS) - 1});
    loader->ForAllComponents([&](fwRefContainer<ComponentData> component) {
        start_component(*component.GetRef(), count, arguments);
    });
}
}

int main(int count, char** arguments) {
    const int output = dup(STDOUT_FILENO);
    if (output < 0 || dup2(STDERR_FILENO, STDOUT_FILENO) < 0) return 1;
    try {
        load(count, arguments);
    } catch (const std::exception& error) {
        write_packet(output, error.what());
        return 1;
    }
    if (!write_packet(output, {})) return 1;
    _exit(run_scripts(STDIN_FILENO, output, {}) ? 0 : 1);
}
