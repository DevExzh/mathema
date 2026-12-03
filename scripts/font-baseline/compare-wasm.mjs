// Check both browser modules against the same native, public-API SVG bytes.
import { existsSync } from 'node:fs';
import { readFile } from 'node:fs/promises';
import { join } from 'node:path';
import { createHash } from 'node:crypto';
import assert from 'node:assert/strict';

const sums = await readFile(new URL('../../tests/fixtures/font-baseline/SHA256SUMS', import.meta.url), 'utf8');
const hashes = new Map(sums.trimEnd().split('\n').map(line => [line.slice(66), line.slice(0, 64)]));
const formulas = (await readFile(new URL('formulas.tsv', import.meta.url), 'utf8')).trimEnd().split('\n');
if (!process.argv[2]) throw Error('usage: node compare-wasm.mjs ARTIFACT_DIRECTORY');
// build-sizes.sh also uses this judge for its historical, separate builds.
const packaged = existsSync(join(process.argv[2], 'mathema.js'));
for (const [variant, binary] of [['wasm', 'mathema_bg.wasm'], ['wasm-simd', 'mathema_simd128_bg.wasm']]) {
  const dir = packaged ? process.argv[2] : join(process.argv[2], variant);
  const js = await readFile(join(dir, 'mathema.js'));
  const wasm = await import('data:text/javascript;base64,' + js.toString('base64') + '#' + variant);
  await wasm.default({module_or_path: await readFile(join(dir, packaged ? binary : 'mathema_bg.wasm'))});
  const converter = new wasm.MathemaConverter('latex');
  for (const row of formulas) {
    const [name, display, tex] = row.split('\t');
    const parsed = converter.parse(tex);
    const size = name === 'metadata' ? 12.5 : 16;
    for (const [mode, method] of [['text', 'toSvgText'], ['standalone', 'toSvg']]) {
      const svg = parsed[method](size, display === 'true');
      const path = `svg/${name}.web.${mode}.svg`;
      assert.equal(createHash('sha256').update(svg).digest('hex'), hashes.get(path), variant + ' ' + path);
    }
    parsed.free();
  }
  converter.free();
  console.log(`${variant}: ${formulas.length * 2} byte-exact SVGs`);
}
