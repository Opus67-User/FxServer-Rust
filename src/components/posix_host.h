#pragma once

#include <ComponentLoader.h>

#include <pthread.h>
#include <unistd.h>

#include <cstring>
#include <stdexcept>
#include <string>

inline bool write_all(int output, const void* data, size_t size) {
    auto cursor = static_cast<const char*>(data);
    while (size) {
        const auto count = write(output, cursor, size);
        if (count < 0 && errno == EINTR) continue;
        if (count <= 0) return false;
        cursor += count;
        size -= count;
    }
    return true;
}

inline bool write_packet(int output, std::string_view data) {
    const auto size = static_cast<uint32_t>(data.size());
    return write_all(output, &size, sizeof(size)) && write_all(output, data.data(), data.size());
}

inline void set_thread_stack(size_t size) {
    pthread_attr_t attributes;
    if (!pthread_getattr_default_np(&attributes)) {
        pthread_attr_setstacksize(&attributes, size);
        pthread_setattr_default_np(&attributes);
    }
}

inline void start_component(ComponentData& component, int count, char** arguments) {
    for (auto& instance : component.GetInstances()) {
        instance->SetCommandLine(count, arguments);
        if (!instance->Initialize()) {
            throw std::runtime_error("Component " + component.GetName() + " did not start");
        }
    }
}
