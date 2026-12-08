ProbePrefix = 'fxrust:netProbe:'
ProbeBinary = string.rep('a\0\255z', 3072)
ProbeData = { text = 'a\0z', integer = -123, fraction = 1.25, flag = false, values = { 7, 'value' } }

function ProbeValid(value)
    return type(value) == 'table' and value.text == ProbeData.text
        and value.integer == ProbeData.integer and math.type(value.integer) == 'integer'
        and value.fraction == ProbeData.fraction and math.type(value.fraction) == 'float'
        and value.flag == false and type(value.values) == 'table'
        and value.values[1] == 7 and value.values[2] == 'value'
end

function ProbeRecord(case, passed)
    print(('NETWORK-PROBE|%s|%s'):format(case, tostring(passed)))
end
