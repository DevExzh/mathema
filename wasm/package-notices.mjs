#!/usr/bin/env node
// Keep the licence and font notices with every npm package wasm-pack builds.
//
//   node wasm/package-notices.mjs add <pkg-dir>    copy the notices, list them in package.json
//   node wasm/package-notices.mjs check <pkg-dir>  fail unless `npm pack --dry-run` ships them
//   node wasm/package-notices.mjs copy <dir>       copy the notices into a directory (web site)
//   node wasm/package-notices.mjs check-dir <dir>  fail unless the directory holds all of them
//
// The module embeds the Latin Modern fonts, so every distribution of it, the
// npm packages and the static web site alike, must carry the same notices as
// the crate (see NOTICE-FONTS.txt and scripts/verify_package.sh). wasm-pack's
// generated `files` list names only the wasm, JS and typings.

import { execFileSync } from 'node:child_process';
import { copyFile, mkdir, readFile, writeFile } from 'node:fs/promises';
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
if (!['add', 'check', 'copy', 'check-dir'].includes(command) || !dir) {
  console.error('usage: node wasm/package-notices.mjs add|check|copy|check-dir <dir>');
  process.exit(2);
}
const pkgDir = resolve(dir);
const root = new URL('..', import.meta.url);

async function copyNotices() {
  await mkdir(pkgDir, { recursive: true });
  for (const name of NOTICES) {
    await copyFile(new URL(name, root), join(pkgDir, name));
  }
}

async function compareNotices() {
  for (const name of NOTICES) {
    let shipped;
    try {
      shipped = await readFile(join(pkgDir, name));
    } catch {
      console.error(`${pkgDir} is missing ${name}`);
      process.exit(1);
    }
    const source = await readFile(new URL(name, root));
    if (!shipped.equals(source)) {
      console.error(`${join(pkgDir, name)} differs from ${name} in the repository`);
      process.exit(1);
    }
  }
}

if (command === 'add') {
  await copyNotices();
  const manifestPath = join(pkgDir, 'package.json');
  const manifest = JSON.parse(await readFile(manifestPath, 'utf8'));
  manifest.files = [...new Set([...(manifest.files ?? []), ...NOTICES])];
  await writeFile(manifestPath, `${JSON.stringify(manifest, null, 2)}\n`);
  console.log(`added ${NOTICES.length} notices to ${pkgDir}`);
} else if (command === 'copy') {
  await copyNotices();
  console.log(`copied ${NOTICES.length} notices to ${pkgDir}`);
} else if (command === 'check-dir') {
  await compareNotices();
  console.log(`${pkgDir} holds all ${NOTICES.length} notices`);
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
  await compareNotices();
  console.log(`npm pack in ${pkgDir} lists all ${NOTICES.length} notices`);
}
