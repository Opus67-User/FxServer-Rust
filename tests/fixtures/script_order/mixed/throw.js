emit('step', 'throw');
globalThis.kept = 5;
function boom() { throw new Error('expected failure'); }
boom();
