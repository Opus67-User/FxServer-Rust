const path = require('node:path');
const https = require('node:https');

const runtime = process.cwd();
const monitor = path.join(runtime, 'citizen', 'system_resources', 'monitor');
const convars = new Map([
    ['monitorMode', 'true'],
    ['citizen_root', runtime + path.sep],
    ['version', 'FXServer-master SERVER v1.0.0.38781 win32'],
]);

globalThis.IsDuplicityVersion = () => true;
globalThis.GetConvar = (name, fallback) => convars.get(name) ?? fallback;
globalThis.GetCurrentResourceName = () => 'monitor';
globalThis.GetResourceMetadata = (name, key, index) =>
    name === 'monitor' && key === 'version' && index === 0 ? '8.1.2' : null;
globalThis.GetResourcePath = name => name === 'monitor' ? monitor : null;

const startupIpChecks = new Set([
    'api.ipify.org', 'api.myip.com', 'ipv4.jsonip.com', 'api.my-ip.io', 'www.l2.io',
]);

class LoopbackDashboardAgent extends https.Agent {
    createConnection(options, callback) {
        if (options.localAddress !== '127.0.0.1') return super.createConnection(options, callback);
        if (startupIpChecks.delete(options.host)) {
            queueMicrotask(() => callback(new Error('Loopback dashboard does not need a public IP')));
            return;
        }
        return super.createConnection({ ...options, localAddress: undefined }, callback);
    }
}

https.globalAgent = new LoopbackDashboardAgent(https.globalAgent.options);
require(path.join(monitor, 'entrypoint.js'));
