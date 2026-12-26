console.log('CHECK|allowed|fork console');
process.on('message', value => {
    process.send(eval('value + 1'));
    process.disconnect();
});
