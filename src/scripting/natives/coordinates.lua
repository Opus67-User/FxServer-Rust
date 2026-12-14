local as_string = ...
local invoke = Citizen.InvokeNative
local integer = Citizen.ResultAsInteger()
local explicit = Citizen.ReturnResultAnyway()

local function model_hash(model)
    if type(model) == 'string' then return GetHashKey(model) end
    return model
end

function CreateVehicleServerSetter(model, vehicle_type, x, y, z, heading)
    return invoke(0x6ae51d4b, model_hash(model), as_string(vehicle_type), x, y, z, heading, integer)
end

function CreateVehicle(model, x, y, z, heading, networked, mission)
    return invoke(0xdd75460a, model_hash(model), x, y, z, heading, networked, mission, integer)
end

function CreateObject(model, x, y, z, networked, mission, door)
    return invoke(0x2f7aa05c, model_hash(model), x, y, z, networked, mission, door, integer)
end

function CreateObjectNoOffset(model, x, y, z, networked, mission, door)
    return invoke(0x58040420, model_hash(model), x, y, z, networked, mission, door, integer)
end

function CreatePed(ped_type, model, x, y, z, heading, networked, host)
    return invoke(0x0389ef71, ped_type, model_hash(model), x, y, z, heading, networked, host, integer)
end

function CreatePedInsideVehicle(vehicle, ped_type, model, seat, networked, host)
    return invoke(0x3000f092, vehicle, ped_type, model_hash(model), seat, networked, host, integer)
end

function CreateColshapeCircle(x, y, radius)
    return invoke(0xb9c5ac6d, x, y, radius, integer)
end

function CreateColshapeSphere(x, y, z, radius)
    return invoke(0xb6710acb, x, y, z, radius, integer)
end

function CreateColshapeCuboid(x, y, z, width, depth, height)
    return invoke(0x79ae8777, x, y, z, width, depth, height, integer)
end

function CreateColshapeCylinder(x, y, z, radius, height)
    return invoke(0x59ad59ac, x, y, z, radius, height, integer)
end

function CreateColshapeRectangle(x, y, z, width, depth, heading)
    return invoke(0x58c3f669, x, y, z, width, depth, heading, integer)
end

function IsPointInsideColshape(shape, x, y, z)
    return invoke(0x324dcfa6, shape, x, y, z, explicit)
end
