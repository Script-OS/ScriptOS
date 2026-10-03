const fs = require('fs');
const cases = JSON.parse(fs.readFileSync(process.argv[2], 'utf8'));
for (const c of cases) {
  const bytes = Uint8Array.from(c.bytes);
  const valid = WebAssembly.validate(bytes);
  let result = 'not-run';
  if (valid) {
    const instance = new WebAssembly.Instance(new WebAssembly.Module(bytes));
    try { instance.exports.run(); result = 'return'; }
    catch (e) { if (!(e instanceof WebAssembly.RuntimeError)) throw e; result = 'trap'; }
  }
  process.stdout.write(JSON.stringify({name:c.name,valid,execution:result}) + '\n');
}
