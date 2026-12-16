for (const id of ['./a/', './a', './a/index.js', './a/']) {
    try {
        console.log('CHECK|' + id + '|' + require(id));
    } catch (error) {
        console.log('CHECK|' + id + '|' + error.code);
    }
}
console.log('CHECK|DONE');
