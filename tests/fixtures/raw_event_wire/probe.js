addRawEventListener('probe:private', () => console.log('unexpected private delivery'));
onNet('probe:raw', (number, data) => {
    console.log('decoded|' + source + '|' + number + '|' + Array.from(new Uint8Array(data)).join(','));
});
addRawEventHandler('probe:raw', (data, sender) => {
    console.log('wire|' + sender + '|' + source + '|' + Array.from(data).join(','));
});
