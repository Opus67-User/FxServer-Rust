const request = require('http').get('http://127.0.0.1:' + GetConvar('node_test_port', '0') + '/pending', response => {
    let body = '';
    response.on('data', chunk => body += chunk);
    response.on('end', () => console.log('PROBE|http-result|' + body));
});
request.on('finish', () => console.log('PROBE|http-sent'));
request.on('error', error => console.log('PROBE|http-error|' + error.code));
