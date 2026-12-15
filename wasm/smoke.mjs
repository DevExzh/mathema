#!/usr/bin/env node

import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

const directory = resolve(process.argv[2] ?? 'wasm/pkg');
const entry = pathToFileURL(resolve(directory, 'mathema.js'));
const portableFile = 'mathema_bg.wasm';
const simdFile = 'mathema_simd128_bg.wasm';
const fetched = [];
// Node's fetch does not serve file URLs. Supply the same bytes and MIME type
// a static host would and record which asset the public initializer requested.
globalThis.fetch = async (input) => {
  const url = new URL(input instanceof Request ? input.url : input);
  const file = [portableFile, simdFile].find(name => new URL(name, entry).href === url.href);
  assert.ok(file, `Unexpected fetch: ${url}`);
  fetched.push(file);
  return new Response(await readFile(url), { headers: { 'Content-Type': 'application/wasm' } });
};

const fresh = (id) => import(`${entry.href}?${id}`);
async function loadDefault(id, forced, expectedFile) {
  if (forced === undefined) delete globalThis.MATHEMA_FORCE_SIMD;
  else globalThis.MATHEMA_FORCE_SIMD = forced;
  const bindings = await fresh(id);
  fetched.length = 0;
  const [first, second] = await Promise.all([bindings.default(), bindings.default()]);
  assert.equal(first, second);
  assert.deepEqual(fetched, [expectedFile]);
  assert.equal(bindings.initSync(), first);
  bindings.init();
  return bindings;
}

const wasm = await loadDefault('portable', false, portableFile);
const simd = await loadDefault('simd', true, simdFile);
await loadDefault('auto', undefined, simdFile);

// Explicit inputs bypass feature selection, including the older direct form.
globalThis.MATHEMA_FORCE_SIMD = true;
const url = new URL(portableFile, entry);
const bytes = await readFile(url);
const module = new WebAssembly.Module(bytes);
for (const [id, input] of [
  ['url', { module_or_path: url }], ['direct', url],
  ['module', { module_or_path: Promise.resolve(module) }], ['bytes', { module_or_path: bytes }],
]) {
  const bindings = await fresh(id);
  fetched.length = 0;
  await bindings.default(input);
  assert.deepEqual(fetched, id === 'url' || id === 'direct' ? [portableFile] : []);
  assert.match(bindings.latex_to_mathml('x'), /<mi>x<\/mi>/);
}
const sync = await fresh('sync');
assert.equal(sync.initSync({ module }), await sync.default());
assert.match(sync.normalize_latex('x'), /x/);
delete globalThis.MATHEMA_FORCE_SIMD;

async function checkBindings(wasm) {
  const freeSvg = wasm.convertSvg('x^2', 'latex');
  const freeTextSvg = wasm.convertSvg('x^2', 'latex', true);
  if (!freeSvg.includes('<path') || !freeTextSvg.includes('<text')) {
    throw new Error('convertSvg() did not honor its standalone/text backend modes');
  }

  const converter = new wasm.MathemaConverter('latex');
  const parsed = converter.parse('x^2');
  for (const [limits, input, error] of [
    [{ maxInputBytes: 1 }, 'é', /input.*1/i],
    [{ maxNodes: 1 }, 'x+y', /node.*1/i],
    [{ maxDepth: 0 }, 'x^2', /depth.*0/i],
  ]) {
    const limited = new wasm.MathemaConverter('latex');
    limited.configure(limits);
    assert.throws(() => limited.parse(input), error);
    limited.configure({ [Object.keys(limits)[0]]: null });
    limited.parse(input).free();
    limited.free();
  }
  for (const limits of [{ maxnodes: 1 }, { maxDepth: 129 }, { maxNodes: -1 }, { maxInputBytes: 2 ** 32 }, { maxNodes: 1.5 }]) {
    assert.throws(() => converter.configure(limits));
  }
  converter.configure({ maxNodes: 0 });
  assert.throws(() => converter.configure({ maxNodes: 10, maxDepth: 129 }));
  assert.throws(() => converter.parse('x'));
  converter.configure(null);
  converter.parse('x').free();
  for (const [write, bounded] of [['toSvg', 'toSvgWithLimits'], ['toSvgText', 'toSvgTextWithLimits']]) {
    const svg = parsed[write](24, true);
    const bytes = Buffer.byteLength(svg);
    const options = { maxBytes: bytes, fontSizePx: 24, display: true };
    assert.equal(parsed[bounded](options), svg);
    assert.throws(() => parsed[bounded]({ ...options, maxBytes: bytes - 1 }), /output byte limit/);
  }
  const ast = parsed.toAst();
  assert.ok(!wasm.convertSvg('x', 'latex', true, false).includes('<annotation'));
  assert.ok(!parsed.toSvg(16, false, false).includes('<title>'));
  assert.ok(!parsed.toSvgText(16, false, false).includes('<desc>'));
  assert.ok(!parsed.toSvgWithOptions(16, false, 'Equation', undefined, undefined, false).includes('<annotation'));
  const mathmlSource = '<math><mi>x</mi></math>';
  const mathmlConverter = new wasm.MathemaConverter('mathml');
  const mathmlResult = mathmlConverter.parse(mathmlSource);
  for (const render of [
    (metadata) => wasm.convertSvg(mathmlSource, 'mathml', false, metadata),
    (metadata) => mathmlResult.toSvg(16, false, metadata),
    (metadata) => mathmlResult.toSvgText(16, false, metadata),
    (metadata) => mathmlResult.toSvgWithOptions(16, false, undefined, undefined, undefined, metadata),
  ]) {
    assert.ok(render(true).includes('<annotation encoding="application/x-tex">x</annotation>'));
    const svg = render();
    assert.ok(svg.includes('<title>Mathematical expression</title>'));
    assert.ok(!svg.includes('<annotation'));
  }
  mathmlResult.free();
  mathmlConverter.free();
  const labelledSvg = parsed.toSvgWithOptions(16, false, 'Equation', 'x squared', 'eq_1_');
  if (
    !labelledSvg.includes('<title>Equation</title>') ||
    !labelledSvg.includes('aria-label="x squared"') ||
    !labelledSvg.includes('id="eq_1_')
  ) {
    throw new Error('toSvgWithOptions() did not decorate standalone SVG');
  }
  if (!Array.isArray(ast.nodes) || !ast.nodes.some((node) => 'Superscript' in node)) {
    throw new Error(`toAst() did not return a superscript AST: ${JSON.stringify(ast)}`);
  }

  const diagnosticConverter = wasm.MathemaConverter.withOptions('latex', false, false);
  const diagnosticInput = 'é+\\foo{x}\\color{red}{y}';
  const diagnostic = diagnosticConverter.parse(diagnosticInput);
  const structured = diagnostic.diagnosticsStructured();
  const detailed = diagnostic.diagnosticsFor('unicodemath');
  const legacy = JSON.parse(diagnostic.diagnostics());
  const warning = structured.find((entry) => entry.kind === 'Warning');
  const readWarning = detailed.find((entry) => entry.phase === 'read');
  const writeRecord = detailed.find((entry) => entry.phase === 'write');
  const expectedStart = Buffer.byteLength('é+', 'utf8');
  const expectedEnd = expectedStart + Buffer.byteLength('\\foo', 'utf8');
  if (
    !warning ||
    readWarning?.code !== 'undefined_command' ||
    !writeRecord ||
    writeRecord.code !== 'target_loss' ||
    legacy[0]?.kind !== 'Warning' ||
    warning.span?.start !== expectedStart ||
    warning.span?.end !== expectedEnd
  ) {
    throw new Error(
      `structured diagnostic did not preserve its Unicode byte span: ${JSON.stringify(structured)}`,
    );
  }

  const fallback = converter.parse('中');
  const fallbackRecord = fallback
    .diagnosticsFor('svg')
    .find((entry) => entry.phase === 'write');
  if (fallbackRecord?.code !== 'render_missing_glyph') {
    throw new Error(`Unexpected SVG glyph diagnostic: ${JSON.stringify(fallbackRecord)}`);
  }
  const mathml = new wasm.MathemaConverter('mathml');
  const painted = mathml.parse('<math><mstyle mathcolor="var(--ink)"><mi>x</mi></mstyle></math>');
  if (!painted.diagnosticsFor('svg').some((record) => record.code === 'render_host_paint')) {
    throw new Error('Missing host CSS diagnostic');
  }
  painted.free();
  mathml.free();

  // An author's stretch on an operator is a node attribute that
  // `wasm/mathema.d.ts` declares; `type-smoke.ts` checks the same literal
  // against that declaration.
  const stretchyConverter = new wasm.MathemaConverter('mathml');
  const stretchy = stretchyConverter.parse('<math><mo stretchy="true">(</mo></math>');
  assert.deepEqual(stretchy.toAst(), {
    nodes: [{ Attributed: { attrs: { stretchy: true }, content: { Symbol: ['Open', '('] } } }],
    display: 'Block',
  });
  stretchy.free();
  stretchyConverter.free();

  // MathML profiles: round-trip by default, standard on request.
  const profileConverter = new wasm.MathemaConverter('latex');
  const matrix = profileConverter.parse('\\begin{matrix}a&b\\\\c&d\\end{matrix}');
  const roundTrip = matrix.toMathml();
  assert.match(roundTrip, /data-/);
  for (const options of [undefined, null, {}, { profile: null }, { profile: 'round-trip' }]) {
    assert.equal(matrix.toMathml(options), roundTrip);
  }
  const standard = matrix.toMathml({ profile: 'standard' });
  assert.match(standard, /<mtable/);
  assert.doesNotMatch(standard, /data-/);
  assert.throws(() => matrix.toMathml({ profile: 'Standard' }), /unknown variant `Standard`/);
  assert.throws(() => matrix.toMathml({ profle: 'standard' }), /unknown option `profle`/);
  for (const options of ['standard', [], ['standard'], 5, true]) {
    assert.throws(() => matrix.toMathml(options), /MathML options must be an object/);
    assert.throws(() => matrix.diagnosticsFor('mathml', options), /MathML options must be an object/);
  }
  const privateLoss = (records) =>
    records.some((record) => record.phase === 'write' && record.code === 'target_loss' && /private round-trip/.test(record.message));
  assert.ok(privateLoss(matrix.diagnosticsFor('mathml', { profile: 'standard' })));
  assert.ok(!privateLoss(matrix.diagnosticsFor('mathml')));
  assert.ok(!privateLoss(matrix.diagnosticsFor('mathml', { profile: 'round-trip' })));
  assert.throws(() => matrix.diagnosticsFor('omml', { profile: 'standard' }), /only to the mathml target/);
  matrix.free();
  profileConverter.free();

  const asyncParsed = await converter.parseAsync('x+1');
  if (!asyncParsed.toMathml().includes('<math')) {
    throw new Error('parseAsync() did not return a usable ParsedMath result');
  }

  for (const value of [parsed, diagnostic, asyncParsed, fallback]) value.free();
  diagnosticConverter.free();
  converter.free();
  console.log('WASM smoke passed: AST, node attributes, MathML profiles, structured diagnostics, Unicode spans, async parsing, SVG options, disposal');
}

await checkBindings(wasm);
await checkBindings(simd);

const latex = String.raw`\frac{\alpha+1}{x}+\sum_{i=0}^{n}i^2`;
const xmlText = `<math><mtext>${'α &amp; β &lt; γ '.repeat(24)}</mtext></math>`;
const mtef = wasm.convert(latex, 'latex', 'mtef');
assert.match(mtef, /^[0-9a-f]{64,}$/);
for (const [input, from] of [[latex, 'latex'], [xmlText, 'mathml'], [mtef, 'mtef']]) {
  for (const to of ['latex', 'mathml', 'omml', 'unicodemath', 'mtef']) {
    assert.equal(simd.convert(input, from, to), wasm.convert(input, from, to), `${from} to ${to}`);
  }
  for (const textMode of [true, false]) {
    assert.equal(simd.convertSvg(input, from, textMode), wasm.convertSvg(input, from, textMode));
  }
}

for (const marker of ['\uFFFE', '\uFFFF']) {
  // EF BF BE/BF straddles a 16-byte lane boundary in the text storage.
  const input = `\\text{${'x'.repeat(127)}${marker}aé&b}`;
  const expected = wasm.convert(input, 'latex', 'mathml');
  assert.ok(expected.includes('\uFFFD') && !expected.includes(marker));
  assert.equal(simd.convert(input, 'latex', 'mathml'), expected);
}
console.log('WASM scalar and SIMD128 outputs match');
