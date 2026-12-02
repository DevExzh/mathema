#!/usr/bin/env node
// Keep the licence and font notices with every npm package wasm-pack builds.
//
//   node wasm/package-notices.mjs add <pkg-dir>    copy the notices, list them in package.json
//   node wasm/package-notices.mjs check <pkg-dir>  fail unless `npm pack --dry-run` ships them
//
// The module embeds the Latin Modern fonts, so the npm package must carry the
// same notices as the crate (see NOTICE-FONTS.txt and scripts/verify_package.sh).
// wasm-pack's generated `files` list names only the wasm, JS and typings.

import { execFileSync } from 'node:child_process';
import { copyFile, readFile, writeFile } from 'node:fs/promises';
import { join, resolve } from 'node:path';

export const NOTICES = [
  'LICENSE',
  'LICENSE-UNICODE',
  'LICENSE-LATIN-MODERN.txt',
  'LICENSE-LATIN-MODERN-MATH.txt',
  'LICENSE-LPPL-1.3c.txt',
  'MANIFEST-Latin-Modern.txt',
  'MANIFEST-Latin-Modern-Math.txt',
  'NOTICE-FONTS.txt',
];

const [command, dir] = process.argv.slice(2);
if (!['add', 'check'].includes(command) || !dir) {
  console.error('usage: node wasm/package-notices.mjs add|check <pkg-dir>');
  process.exit(2);
}
const pkgDir = resolve(dir);
const root = new URL('..', import.meta.url);

if (command === 'add') {
  for (const name of NOTICES) {
    await copyFile(new URL(name, root), join(pkgDir, name));
  }
  const manifestPath = join(pkgDir, 'package.json');
  const manifest = JSON.parse(await readFile(manifestPath, 'utf8'));
  manifest.files = [...new Set([...(manifest.files ?? []), ...NOTICES])];
  await writeFile(manifestPath, `${JSON.stringify(manifest, null, 2)}\n`);
  console.log(`added ${NOTICES.length} notices to ${pkgDir}`);
} else {
  const output = execFileSync('npm', ['pack', '--dry-run', '--json', '--ignore-scripts'], {
    cwd: pkgDir,
    encoding: 'utf8',
    env: { ...process.env, npm_config_loglevel: 'error' },
  });
  const packed = new Set(JSON.parse(output)[0].files.map((file) => file.path));
  const missing = NOTICES.filter((name) => !packed.has(name));
  if (missing.length > 0) {
    console.error(`npm pack in ${pkgDir} omits: ${missing.join(', ')}`);
    process.exit(1);
  }
  for (const name of NOTICES) {
    const [shipped, source] = await Promise.all([
      readFile(join(pkgDir, name)),
      readFile(new URL(name, root)),
    ]);
    if (!shipped.equals(source)) {
      console.error(`${join(pkgDir, name)} differs from ${name} in the repository`);
      process.exit(1);
    }
  }
  console.log(`npm pack in ${pkgDir} lists all ${NOTICES.length} notices`);
}
