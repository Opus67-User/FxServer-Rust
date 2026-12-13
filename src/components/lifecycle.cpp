#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <functional>
#include <string>
#include <vector>

namespace {
struct Reference {
    virtual ~Reference() = 0;
    virtual void AddRef() = 0;
    virtual bool Release() = 0;
};

struct Component : Reference {
    virtual bool Initialize() = 0;
};

struct ComponentData : Reference {
    virtual Component* CreateComponent() = 0;
    virtual std::string GetName() = 0;
};

template<typename T>
struct Handle {
    T* value;

    Handle(const Handle& other) : value(other.value) {
        if (value) value->AddRef();
    }

    ~Handle() {
        if (value) value->Release();
    }
};

using Visitor = std::function<void(Handle<ComponentData>)>;
using GetLoader = void* (*)();
using Initialize = void (*)(void*);
using ForEach = void (*)(void*, const Visitor&);
using Instances = const std::vector<Handle<Component>>& (*)(ComponentData*);
enum class Action : unsigned char { Reject, Initialize, Skip };
using Accept = Action (*)(void*, const char*, size_t, void*);
}

extern "C" bool cfx_activate(void* component) noexcept {
    try {
        return component && static_cast<Component*>(component)->Initialize();
    } catch (...) {
        return false;
    }
}

extern "C" bool cfx_initialize(HMODULE core, void* state, Accept accept,
    const char* inspect, size_t* instance_count) noexcept {
    if (!inspect || !instance_count) return false;
    auto get = reinterpret_cast<GetLoader>(GetProcAddress(core, "?GetInstance@ComponentLoader@@SA@XZ"));
    auto init = reinterpret_cast<Initialize>(GetProcAddress(core, "?Initialize@ComponentLoader@@QEAAXXZ"));
    auto visit = reinterpret_cast<ForEach>(GetProcAddress(core,
        "?ForAllComponents@ComponentLoader@@QEAAXAEBV?$function@$$A6AXV?$fwRefContainer@VComponentData@@@@@Z@std@@@Z"));
    auto instances = reinterpret_cast<Instances>(GetProcAddress(core,
        "?GetInstances@ComponentData@@QEBAAEBV?$vector@V?$fwRefContainer@VComponent@@@@V?$allocator@V?$fwRefContainer@VComponent@@@@@std@@@std@@XZ"));
    if (!get || !init || !visit || !instances) return false;

    try {
        auto loader = get();
        if (!loader) return false;
        init(loader);
        bool ok = true;
        visit(loader, [&](Handle<ComponentData> item) {
            if (!ok || !item.value) {
                ok = false;
                return;
            }
            auto name = item.value->GetName();
            for (const auto& instance : instances(item.value)) {
                if (!instance.value) {
                    ok = false;
                    return;
                }
                auto action = accept(state, name.data(), name.size(), instance.value);
                if (action == Action::Reject || (action == Action::Initialize && !instance.value->Initialize())) {
                    ok = false;
                    return;
                }
            }
        });
        if (!ok) return false;
        bool found = false;
        visit(loader, [&](Handle<ComponentData> item) {
            if (item.value && item.value->GetName() == inspect) {
                if (found) ok = false;
                *instance_count = instances(item.value).size();
                found = true;
            }
        });
        return ok && found;
    } catch (...) {
        return false;
    }
}
