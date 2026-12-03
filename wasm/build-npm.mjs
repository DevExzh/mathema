#!/usr/bin/env node
import { execFileSync } from 'node:child_process';
import { copyFile, mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('..', import.meta.url));
const output = resolve(process.argv[2] ?? join(root, 'wasm/pkg'));
const scratch = await mkdtemp(join(tmpdir(), 'mathema-wasm-'));
const portable = join(scratch, 'portable');
const simd = join(scratch, 'simd128');

function build(dir, features) {
  const env = { ...process.env };
  const flag = `-Ctarget-feature=${features}`;
  if (env.CARGO_ENCODED_RUSTFLAGS !== undefined) {
    env.CARGO_ENCODED_RUSTFLAGS = [env.CARGO_ENCODED_RUSTFLAGS, flag].filter(Boolean).join('\x1f');
  } else {
    env.RUSTFLAGS = [env.RUSTFLAGS, flag].filter(Boolean).join(' ');
  }
  execFileSync('wasm-pack', [
    'build', '.', '--target', 'web', '--out-dir', dir, '--release',
    '--', '--locked', '--no-default-features', '--features', 'wasm,render',
  ], { cwd: root, env, stdio: 'inherit' });
}

try {
  build(portable, '-relaxed-simd,-simd128');
  build(simd, '+simd128');
  // A caller can supply either binary to init or initSync on a SIMD-capable
  // host. Both must agree on the complete bindgen ABI, including closures.
  for (const name of ['mathema.js', 'mathema.d.ts', 'mathema_bg.wasm.d.ts']) {
    const original = await readFile(join(portable, name));
    if (!original.equals(await readFile(join(simd, name)))) {
      throw Error(`Portable and SIMD128 wasm-bindgen output differs in ${name}`);
    }
  }

  // Replace only bindgen's default asset URL. Its exports, explicit inputs,
  // streaming, retry logic and synchronous initialization stay in its hands.
  const glue = await readFile(join(portable, 'mathema.js'), 'utf8');
  const parts = glue.split("new URL('mathema_bg.wasm', import.meta.url)");
  if (parts.length !== 2) throw Error('Expected one default Wasm URL in the wasm-bindgen glue');
  const selector = await readFile(new URL('./default-wasm-url.js', import.meta.url), 'utf8');
  await writeFile(join(portable, 'mathema.js'), parts.join('mathemaDefaultWasmUrl()') + '\n' + selector);
  await copyFile(join(simd, 'mathema_bg.wasm'), join(portable, 'mathema_simd128_bg.wasm'));
  await copyFile(new URL('./README.md', import.meta.url), join(portable, 'README.md'));
  const manifest = JSON.parse(await readFile(join(portable, 'package.json'), 'utf8'));
  manifest.name = '@devexzh/mathema';
  manifest.files.push('mathema_simd128_bg.wasm');
  await writeFile(join(portable, 'package.json'), JSON.stringify(manifest, null, 2) + '\n');
  execFileSync(process.execPath, ['wasm/package-notices.mjs', 'add', portable], { cwd: root, stdio: 'inherit' });

  const { files } = JSON.parse(await readFile(join(portable, 'package.json'), 'utf8'));
  await mkdir(join(output, 'fonts'), { recursive: true });
  for (const name of [...files, 'README.md', 'package.json']) {
    await copyFile(join(portable, name), join(output, name));
  }
  console.log(`Built ${manifest.name}@${manifest.version} in ${output}`);
} finally {
  await rm(scratch, { recursive: true, force: true });
}
