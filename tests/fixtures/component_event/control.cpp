#include "server_create.cpp"

extern "C" bool test_native_event(HMODULE module, Observer receiver) {
    auto event = server_create_event(module);
    if (!event || *event || GetModuleHandleW(L"citizen-server-impl.dll") ||
        GetModuleHandleW(L"svadhesive.dll")) return false;
    auto id = cfx_connect_server_create(module, receiver);
    if (id != 0 || !*event) return false;
    if (!(*event)(nullptr)) return false;
    cfx_disconnect_server_create(module, id);
    return !*event && (*event)(nullptr);
}
