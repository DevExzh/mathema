#!/usr/bin/env node
// Stage the same original fonts and licences in npm, native, and site releases.
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { copyFile, mkdir, mkdtemp, readFile, readdir, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { basename, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = new URL('..', import.meta.url);
const notices = [
  'LICENSE',
  'NOTICE',
  'LICENSE-UNICODE',
  'LICENSE-W3C',
  'LICENSE-LATIN-MODERN.txt',
  'LICENSE-LATIN-MODERN-MATH.txt',
  'LICENSE-LPPL-1.3c.txt',
  'MANIFEST-Latin-Modern.txt',
  'MANIFEST-Latin-Modern-Math.txt',
  'NOTICE-FONTS.txt',
  'NOTICE-MATHEMA-FONT-DATA.txt',
];
const files = new Map(notices.map(name => [name, new URL(name, root)]));
const fonts = new Map();
const notice = await readFile(new URL('NOTICE-FONTS.txt', root), 'utf8');
for (const [, digest, path] of notice.matchAll(/^\s*([0-9a-f]{64})\s+(src\/render\/fonts\/\S+\.otf)$/gm)) {
  const name = basename(path);
  const source = new URL(path, root);
  const bytes = await readFile(source);
  if (createHash('sha256').update(bytes).digest('hex') !== digest) {
    throw Error(`Original font differs from NOTICE-FONTS.txt: ${name}`);
  }
  files.set(`fonts/${name}`, source);
  fonts.set(name, bytes);
}
if (fonts.size !== 13) throw Error('Expected 13 distinct Latin Modern inputs');

async function copyFiles(dir) {
  await mkdir(join(dir, 'fonts'), { recursive: true });
  for (const [name, source] of files) await copyFile(source, join(dir, name));
}

async function checkFiles(dir) {
  for (const [name, source] of files) {
    if (!(await readFile(join(dir, name))).equals(await readFile(source))) {
      throw Error(`Distributed ${name} differs from its source`);
    }
  }
  console.log(`${dir}: ${notices.length} notices and ${fonts.size} original fonts verified`);
}

async function checkBinary(path) {
  const artifact = await readFile(path);
  for (const [name, bytes] of fonts) {
    if (artifact.includes(bytes)) throw Error(`${path} contains the original ${name}`);
  }
  console.log(`${path}: 0 of ${fonts.size} original fonts linked`);
}

async function checkPackage(dir, output) {
  const scratch = await mkdtemp(join(tmpdir(), 'mathema-npm-'));
  try {
    execFileSync('npm', ['pack', '--silent', '--ignore-scripts', '--pack-destination', scratch], {
      cwd: dir, stdio: 'inherit',
    });
    const archives = (await readdir(scratch)).filter(name => name.endsWith('.tgz'));
    if (archives.length !== 1) throw Error('Expected one npm archive');
    const [filename] = archives;
    execFileSync('tar', ['-xzf', join(scratch, filename), '-C', scratch], { stdio: 'inherit' });
    const extracted = join(scratch, 'package');
    const manifest = JSON.parse(await readFile(join(extracted, 'package.json'), 'utf8'));
    if (manifest.name !== '@devexzh/mathema') throw Error('Incorrect npm package name');
    if (manifest.license !== 'Apache-2.0 AND Unicode-3.0 AND LPPL-1.3c AND W3C-20150513') {
      throw Error('Incorrect npm package license');
    }
    await checkFiles(extracted);
    const modules = (await readdir(extracted, { recursive: true })).filter(path => path.endsWith('.wasm'));
    if (modules.sort().join(',') !== 'mathema_bg.wasm,mathema_simd128_bg.wasm') {
      throw Error(`Expected the portable and SIMD128 modules in ${filename}`);
    }
    for (const path of modules) await checkBinary(join(extracted, path));
    execFileSync(process.execPath, [fileURLToPath(new URL('smoke.mjs', import.meta.url)), extracted], {
      stdio: 'inherit',
    });
    if (output) await copyFile(join(scratch, filename), output);
    console.log(`Verified npm archive ${filename}`);
  } finally {
    await rm(scratch, { recursive: true, force: true });
  }
}

async function checkSite(dir) {
  await checkFiles(join(dir, 'notices'));
  const modules = (await readdir(dir, { recursive: true })).filter(path => path.endsWith('.wasm'));
  const buffers = [];
  for (const path of modules) {
    await checkBinary(join(dir, path));
    buffers.push(await readFile(join(dir, path)));
  }
  for (const name of ['mathema_bg.wasm', 'mathema_simd128_bg.wasm']) {
    const built = await readFile(new URL(`wasm/pkg/${name}`, root));
    if (!buffers.some(bytes => bytes.equals(built))) throw Error(`Static site omits ${name}`);
  }
}

const [command, ...paths] = process.argv.slice(2);
if (command === 'check' && (paths.length === 1 || paths.length === 2)) {
  await checkPackage(resolve(paths[0]), paths[1]);
} else if (command === 'check-binaries' && paths.length) {
  for (const path of paths) await checkBinary(path);
} else if (paths.length === 1) {
  const dir = resolve(paths[0]);
  switch (command) {
    case 'copy': await copyFiles(dir); break;
    case 'check-dir': await checkFiles(dir); break;
    case 'check-site': await checkSite(dir); break;
    case 'add': {
      await copyFiles(dir);
      const path = join(dir, 'package.json');
      const manifest = JSON.parse(await readFile(path, 'utf8'));
      manifest.files = [...new Set([...(manifest.files ?? []), ...files.keys()])];
      await writeFile(path, JSON.stringify(manifest, null, 2) + '\n');
      break;
    }
    default: throw Error(`Unknown command ${command}`);
  }
} else {
  throw Error('Usage: package-notices.mjs check DIR [OUTPUT.tgz], add|copy|check-dir|check-site DIR, or check-binaries FILE...');
}
