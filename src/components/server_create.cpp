#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <atomic>
#include <list>
#include <map>
#include <memory>
#include <string>
#include <unordered_map>
#include <vector>
#define EXPORTED_TYPE __declspec(dllimport)
#include <EventCore.h>

namespace fx {
class ServerInstanceBase;
}

namespace {
using ServerCreate = fwEvent<fx::ServerInstanceBase*>;
using Observer = void (*)();

ServerCreate* server_create_event(HMODULE instance) {
    if (!instance) return nullptr;
    return reinterpret_cast<ServerCreate*>(GetProcAddress(instance,
        "?OnServerCreate@ServerInstanceBase@fx@@2V?$fwEvent@PEAVServerInstanceBase@fx@@@@A"));
}
}

extern "C" size_t cfx_connect_server_create(HMODULE instance, Observer observer) noexcept {
    auto event = server_create_event(instance);
    if (!event || !observer) return SIZE_MAX;
    try {
        return event->Connect([observer](fx::ServerInstanceBase*) {
            observer();
        });
    } catch (...) {
        return SIZE_MAX;
    }
}

extern "C" void cfx_disconnect_server_create(HMODULE instance, size_t cookie) noexcept {
    if (auto event = server_create_event(instance)) {
        event->Disconnect(cookie);
    }
}
