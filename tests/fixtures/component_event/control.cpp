#include "server_create.cpp"

extern "C" bool test_native_event(HMODULE module, Observer receiver, size_t (*count)()) {
    auto event = server_create_event(module);
    if (!event || *event || GetModuleHandleW(L"citizen-server-impl.dll") ||
        GetModuleHandleW(L"svadhesive.dll")) return false;
    std::vector<int> calls;
    auto first = event->Connect([&](fx::ServerInstanceBase*) { calls.push_back(1); });
    auto id = cfx_connect_server_create(module, receiver);
    auto last = event->Connect([&](fx::ServerInstanceBase*) { calls.push_back(2); }, 50);
    if (id == SIZE_MAX || !*event) return false;

    auto stop = [&](fx::ServerInstanceBase*) {
        calls.push_back(3);
        return false;
    };
    auto before = event->Connect(stop, -1);
    if ((*event)(nullptr) || calls != std::vector<int>{3} || count() != 0) return false;
    event->Disconnect(before);

    calls.clear();
    auto between = event->Connect(stop, 1);
    if ((*event)(nullptr) || calls != std::vector<int>{1, 3} || count() != 1) return false;
    event->Disconnect(between);

    calls.clear();
    if (!(*event)(nullptr) || calls != std::vector<int>{1, 2} || count() != 2) return false;
    cfx_disconnect_server_create(module, id);
    event->Disconnect(first);
    event->Disconnect(last);
    return !*event && (*event)(nullptr);
}
