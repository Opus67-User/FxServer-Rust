const assert = require('node:assert/strict');
const { createHash } = require('node:crypto');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

let dispatch;
const context = vm.createContext({
    console, setImmediate,
    GetCurrentResourceName: () => 'audit_38781_events',
    IsDuplicityVersion: () => true,
    RegisterResourceAsEventHandler() {},
    TriggerEventInternal: (name, bytes) => dispatch(name, bytes, ''),
    Citizen: {
        setEventFunction(handler) { dispatch = handler; },
        setStackTraceFunction() {},
        setUnhandledPromiseRejectionFunction() {},
        setDeleteRefFunction() {},
        setCallRefFunction() {},
        setDuplicateRefFunction() {},
        submitBoundaryStart() {},
        submitBoundaryEnd() {},
    }
});
const files = {
    'msgpack.js': 'f523afd1902ad1a6975cc0d52bfc2ccf9a0fa92f6a76300019e10e93a393ddd0',
    'eventemitter2.js': '43d978620a09e0cd591703ae557d300bff4d2a96fb24acc5ea97faf010be58f6',
    'main.js': '03249a44e90e0370fba314f5b39e899d61597dd565db44491090f49ad0d0c156'
};
for (const [file, hash] of Object.entries(files)) {
    const filename = path.join(process.argv[2], 'citizen/scripting/v8', file);
    const bytes = fs.readFileSync(filename);
    assert.equal(createHash('sha256').update(bytes).digest('hex'), hash, filename);
    vm.runInContext(bytes.toString('utf8'), context, { filename });
}
const filename = path.join(__dirname, 'fixtures/audit_38781_events/probe.js');
vm.runInContext(fs.readFileSync(filename, 'utf8'), context, { filename });
