const [kind] = process.argv.slice(2);
const output = { marker: '\x01["log","broken"]\n\x01\n', unfinished: 'no line end', large: 'x'.repeat(3 * 1024 * 1024) + '\n' };
process.stdout.write(output[kind] ?? '', () => {
    if (process.send) process.send(kind, () => process.disconnect());
});
