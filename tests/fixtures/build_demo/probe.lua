local text = assert(LoadResourceFile('build_demo','dist/output.js'))
print('CHECK|bundle|'..assert(text:match('DEMO_%d+')))
