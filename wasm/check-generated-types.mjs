#!/usr/bin/env node
// Check the TypeScript declarations against the Rust types they mirror.
//
// `wasm/mathema.d.ts` is written by hand and embedded into the wasm-bindgen
// declaration. This script parses the serde-visible Rust types (the AST,
// node attributes, diagnostics and the binding's option objects) and fails
// when a declared field, variant, tuple arity or field type is missing, extra
// or different. It then checks that the generated declaration embeds the
// shared file and exposes the expected method signatures.

import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';

const generatedPath = process.argv[2];
if (!generatedPath) {
  console.error('usage: node wasm/check-generated-types.mjs <generated-mathema.d.ts> [shared-mathema.d.ts]');
  process.exit(2);
}
const sharedPath = process.argv[3] ?? new URL('./mathema.d.ts', import.meta.url);

const read = (path) => readFile(path instanceof URL ? path : resolve(path), 'utf8');
const source = (relative) => new URL(`../${relative}`, import.meta.url);
const generated = await read(generatedPath);
const shared = await read(sharedPath);

const errors = [];
const fail = (message) => errors.push(message);
// A source this script cannot parse is a failure with a message, not a trace.
const abort = (error) => {
  console.error(`declaration check could not parse its inputs: ${error?.message ?? error}`);
  process.exit(1);
};
process.on('uncaughtException', abort);
process.on('unhandledRejection', abort);

// ---------------------------------------------------------------------------
// Rust

/**
 * Remove comments, keeping string literals intact. Raw strings become plain
 * strings and char literals become `'_'`, so later scans only meet plain
 * strings and no quote or bracket inside a literal.
 */
function stripRustComments(text) {
  let out = '';
  for (let i = 0; i < text.length;) {
    const raw = /^b?r(#*)"/.exec(text.slice(i, i + 260));
    const char = /^b?'(?:\\(?:x[0-9a-fA-F]{2}|u\{[0-9a-fA-F]{1,6}\}|.)|[^\\'\n])'/u.exec(text.slice(i, i + 16));
    const identifier = i > 0 && /[\w]/.test(text[i - 1]);
    if (raw && !identifier) {
      const close = `"${raw[1]}`;
      const end = text.indexOf(close, i + raw[0].length);
      if (end < 0) throw new Error('unterminated raw string');
      out += JSON.stringify(text.slice(i + raw[0].length, end));
      i = end + close.length;
    } else if (char && !identifier) {
      out += "'_'";
      i += char[0].length;
    } else if (text[i] === '"') {
      const end = scanString(text, i);
      out += text.slice(i, end);
      i = end;
    } else if (text.startsWith('//', i)) {
      while (i < text.length && text[i] !== '\n') i++;
    } else if (text.startsWith('/*', i)) {
      const end = text.indexOf('*/', i + 2);
      i = end < 0 ? text.length : end + 2;
    } else {
      out += text[i++];
    }
  }
  return out;
}

function scanString(text, start) {
  let i = start + 1;
  while (i < text.length && text[i] !== '"') i += text[i] === '\\' ? 2 : 1;
  return i + 1;
}

/** Index just past the bracket that closes the one at `open`. */
function closing(text, open) {
  const pairs = { '(': ')', '[': ']', '{': '}', '<': '>' };
  const stack = [];
  for (let i = open; i < text.length; i++) {
    const c = text[i];
    if (c === '"') {
      i = scanString(text, i) - 1;
    } else if (c in pairs) {
      // `->` and comparison operators do not occur in type declarations.
      stack.push(pairs[c]);
    } else if (c === stack.at(-1)) {
      stack.pop();
      if (!stack.length) return i + 1;
    }
  }
  throw new Error(`unbalanced bracket at ${open}`);
}

/** Split at top-level commas. */
function splitTopLevel(text) {
  const parts = [];
  let depth = 0;
  let start = 0;
  for (let i = 0; i < text.length; i++) {
    const c = text[i];
    if (c === '"') i = scanString(text, i) - 1;
    else if ('([{<'.includes(c)) depth++;
    else if (')]}>'.includes(c)) depth--;
    else if (c === ',' && depth === 0) {
      parts.push(text.slice(start, i));
      start = i + 1;
    }
  }
  parts.push(text.slice(start));
  return parts.map((part) => part.trim()).filter(Boolean);
}

/** Split leading `#[...]` and the AST macro's `@serde(...)` from an item. */
function takeAttributes(text) {
  const attributes = [];
  let rest = text.trim();
  for (;;) {
    const match = /^(#\[|@serde\()/.exec(rest);
    if (!match) return { attributes, rest };
    const end = closing(rest, match[0].length - 1);
    attributes.push(rest.slice(0, end));
    rest = rest.slice(end).trim();
  }
}

/** Index of the `#` that opens the attribute whose `]` is at `close`. */
function attributeStart(code, close) {
  let depth = 0;
  for (let i = close; i >= 0; i--) {
    const c = code[i];
    if (c === '"') {
      do i--; while (i >= 0 && !(code[i] === '"' && code[i - 1] !== '\\'));
    } else if (c === ']') depth++;
    else if (c === '[' && --depth === 0) return code[i - 1] === '#' ? i - 1 : -1;
  }
  return -1;
}

/** The `#[...]` attributes directly before `index`, however they are wrapped. */
function precedingAttributes(code, index) {
  const attributes = [];
  for (let at = index; ;) {
    let end = at;
    while (end > 0 && /\s/.test(code[end - 1])) end--;
    if (code[end - 1] !== ']') return attributes;
    const start = attributeStart(code, end - 1);
    if (start < 0) return attributes;
    attributes.unshift(code.slice(start, end));
    at = start;
  }
}

// Serde keys this script models. Any other key (`tag`, `untagged`,
// `flatten`, `serialize_with`, `into`, ...) can change the JavaScript shape,
// so it fails the check until the script learns it.
const containerSerdeKeys = new Set(['rename', 'rename_all', 'try_from', 'remote', 'deny_unknown_fields', 'default']);
const memberSerdeKeys = new Set(['rename', 'skip', 'skip_serializing', 'skip_serializing_if', 'default', 'deserialize_with']);

/** Serde keys used in attributes that are not in `allowed`. */
function unsupportedSerdeKeys(attributes, allowed) {
  const keys = [];
  for (const attribute of attributes) {
    for (const match of attribute.matchAll(/(?:^@|\b)serde\s*\(/g)) {
      const open = match.index + match[0].length - 1;
      for (const part of splitTopLevel(attribute.slice(open + 1, closing(attribute, open) - 1))) {
        const key = part.split('=')[0].trim();
        if (!allowed.has(key)) keys.push(key);
      }
    }
  }
  return keys;
}

function serdeOption(attributes, key) {
  for (const attribute of attributes) {
    if (!/\bserde\b|^@serde/.test(attribute)) continue;
    const match = new RegExp(`\\b${key}\\s*=\\s*"([^"]*)"`).exec(attribute);
    if (match) return match[1];
  }
  return undefined;
}

const serdeFlag = (attributes, key) =>
  attributes.some((attribute) => /\bserde\b|^@serde/.test(attribute) && new RegExp(`\\b${key}\\b(?!\\s*=)`).test(attribute));

function renameAll(name, rule) {
  const words = name.replace(/([a-z0-9])([A-Z])/g, '$1 $2').split(/[ _]/).map((word) => word.toLowerCase());
  switch (rule) {
    case undefined: return name;
    case 'camelCase': return words[0] + words.slice(1).map((w) => w[0].toUpperCase() + w.slice(1)).join('');
    case 'snake_case': return words.join('_');
    case 'kebab-case': return words.join('-');
    case 'lowercase': return name.toLowerCase();
    default: throw new Error(`unsupported serde rename_all rule: ${rule}`);
  }
}

/** Parse a Rust type expression into `{ name, args }` or `{ tuple }`. */
function parseRustType(text) {
  let type = text.trim().replace(/^&\s*(?:'\w+\s+)?/, '');
  if (type.startsWith('(')) return { tuple: splitTopLevel(type.slice(1, -1)).map(parseRustType) };
  const open = type.indexOf('<');
  if (open < 0) return { name: type.split('::').at(-1), args: [] };
  const name = type.slice(0, open).trim().split('::').at(-1);
  return { name, args: splitTopLevel(type.slice(open + 1, closing(type, open) - 1)).map(parseRustType) };
}

/** Parse every struct and enum in a Rust source into a map by name. */
function parseRustItems(text, file) {
  const code = stripRustComments(text);
  const items = new Map();
  const declaration = /(?:^|\n)[ \t]*(?:pub(?:\([^)]*\))?\s+)?(struct|enum)\s+([A-Z][A-Za-z0-9_]*)\b/g;
  for (const match of code.matchAll(declaration)) {
    const [, kind, name] = match;
    let at = match.index + match[0].length;
    while (/\s/.test(code[at])) at++;
    if (code[at] !== "{") continue; // tuple or unit struct
    const end = closing(code, at);
    const body = code.slice(at + 1, end - 1);
    if (body.includes('$')) continue; // a macro_rules! template, not the type
    const attributes = precedingAttributes(code, match.index);
    const unsupported = unsupportedSerdeKeys(attributes, containerSerdeKeys).map((key) => `${name}: serde(${key})`);
    const rule = serdeOption(attributes, 'rename_all');
    const members = [];
    for (const part of splitTopLevel(body)) {
      const { attributes: own, rest } = takeAttributes(part);
      const memberName = /^(?:pub(?:\([^)]*\))?\s+)?(\w+)/.exec(rest)?.[1];
      unsupported.push(...unsupportedSerdeKeys(own, memberSerdeKeys).map((key) => `${name}::${memberName}: serde(${key})`));
      if (serdeFlag(own, 'skip') || serdeFlag(own, 'skip_serializing')) continue;
      const rename = serdeOption(own, 'rename');
      if (kind === 'struct') {
        const field = /^(?:pub(?:\([^)]*\))?\s+)?([a-z_][A-Za-z0-9_]*)\s*:([\s\S]*)$/.exec(rest);
        if (!field) throw new Error(`could not parse field of ${name} in ${file}: ${rest}`);
        members.push({
          name: rename ?? renameAll(field[1], rule),
          type: parseRustType(field[2]),
          skipped: serdeOption(own, 'skip_serializing_if') !== undefined,
        });
      } else {
        const variant = /^([A-Z][A-Za-z0-9_]*)\s*([\s\S]*)$/.exec(rest);
        if (!variant) throw new Error(`could not parse variant of ${name} in ${file}: ${rest}`);
        const shape = variant[2].trim();
        const member = { name: rename ?? renameAll(variant[1], rule), rust: variant[1] };
        if (shape.startsWith('(')) {
          member.items = splitTopLevel(shape.slice(1, -1)).map((item) => {
            const { attributes: itemAttributes, rest: itemRest } = takeAttributes(item);
            unsupported.push(...unsupportedSerdeKeys(itemAttributes, memberSerdeKeys).map((key) => `${name}::${variant[1]}: serde(${key})`));
            return parseRustType(itemRest);
          });
        } else if (shape.startsWith('{')) {
          member.fields = splitTopLevel(shape.slice(1, -1)).flatMap((field) => {
            const { attributes: fieldAttributes, rest: fieldRest } = takeAttributes(field);
            const parsed = /^([a-z_][A-Za-z0-9_]*)\s*:([\s\S]*)$/.exec(fieldRest);
            if (!parsed) throw new Error(`could not parse field of ${name}::${variant[1]} in ${file}: ${fieldRest}`);
            unsupported.push(...unsupportedSerdeKeys(fieldAttributes, memberSerdeKeys).map((key) => `${name}::${variant[1]}.${parsed[1]}: serde(${key})`));
            if (serdeFlag(fieldAttributes, 'skip') || serdeFlag(fieldAttributes, 'skip_serializing')) return [];
            return {
              name: serdeOption(fieldAttributes, 'rename') ?? parsed[1],
              type: parseRustType(parsed[2]),
              skipped: serdeOption(fieldAttributes, 'skip_serializing_if') !== undefined,
            };
          });
        } else if (shape) {
          throw new Error(`unexpected variant shape in ${name}::${variant[1]} in ${file}: ${shape}`);
        }
        members.push(member);
      }
    }
    if (!items.has(name)) items.set(name, { kind, name, members, file, unsupported });
  }
  return items;
}

/** The string each variant maps to in `fn <method>(self) -> &'static str`. */
function stringMethod(text, type, method) {
  const code = stripRustComments(text);
  const impl = new RegExp(`impl\\s+${type}\\s*\\{`).exec(code);
  if (!impl) throw new Error(`could not find impl ${type}`);
  const body = code.slice(impl.index, closing(code, impl.index + impl[0].length - 1));
  const fn = new RegExp(`fn\\s+${method}\\b[^{]*\\{`).exec(body);
  if (!fn) throw new Error(`could not find ${type}::${method}`);
  const fnBody = body.slice(fn.index, closing(body, fn.index + fn[0].length - 1));
  return new Map([...fnBody.matchAll(/Self::([A-Z][A-Za-z0-9_]*)\s*=>\s*"([^"]*)"/g)].map(([, v, s]) => [v, s]));
}

const rustFiles = {
  ast: 'src/ast/mod.rs',
  attrs: 'src/ast/attrs.rs',
  length: 'src/ast/length.rs',
  error: 'src/error.rs',
  converter: 'src/wasm/converter.rs',
  mathml: 'src/writer/mathml.rs',
};
const rustText = {};
for (const [key, file] of Object.entries(rustFiles)) rustText[key] = await read(source(file));
const rust = new Map();
for (const key of ['ast', 'attrs', 'length']) {
  for (const [name, item] of parseRustItems(rustText[key], rustFiles[key])) rust.set(name, item);
}
const errorItems = parseRustItems(rustText.error, rustFiles.error);
const converterItems = parseRustItems(rustText.converter, rustFiles.converter);
const mathmlItems = parseRustItems(rustText.mathml, rustFiles.mathml);

// ---------------------------------------------------------------------------
// TypeScript

function tokenizeTs(text) {
  const tokens = [];
  const pattern = /\s+|\/\*[\s\S]*?\*\/|\/\/[^\n]*|"(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*'|[A-Za-z_$][\w$.]*|\d+|[{}[\]()|;:?,<>=&]/gy;
  for (let match; (match = pattern.exec(text));) {
    const token = match[0];
    if (/^\s|^\/[*/]/.test(token)) continue;
    tokens.push(token);
    if (pattern.lastIndex === text.length) break;
  }
  return tokens;
}

/** Parse one exported `interface` or `type` declaration by name. */
function tsDeclaration(text, name) {
  const match = new RegExp(`export\\s+(interface|type)\\s+${name}\\b`).exec(text);
  if (!match) return undefined;
  const tokens = tokenizeTs(text.slice(match.index + match[0].length));
  let at = 0;
  const peek = () => tokens[at];
  const expect = (token) => {
    if (tokens[at] !== token) throw new Error(`${name}: expected ${token}, found ${tokens[at]}`);
    at++;
  };
  function members() {
    expect('{');
    const fields = [];
    while (peek() !== '}') {
      if (peek() === 'readonly') at++;
      const field = tokens[at++];
      const optional = peek() === '?';
      if (optional) at++;
      expect(':');
      fields.push({ name: field, optional, type: union() });
      if (peek() === ';' || peek() === ',') at++;
    }
    expect('}');
    return { k: 'object', fields };
  }
  function primary() {
    let type;
    const token = peek();
    if (token === '{') type = members();
    else if (token === '(') {
      at++;
      type = union();
      expect(')');
    } else if (token === '[') {
      at++;
      const items = [];
      while (peek() !== ']') {
        items.push(union());
        if (peek() === ',') at++;
      }
      expect(']');
      type = { k: 'tuple', items };
    } else if (/^["']/.test(token)) {
      at++;
      type = { k: 'literal', value: token.slice(1, -1) };
    } else if (/^[A-Za-z_$]/.test(token ?? '')) {
      at++;
      if (peek() === '<') throw new Error(`${name}: unsupported generic syntax ${token}<...>; write T[] or name a declared type`);
      type = { k: 'ref', name: token };
    } else {
      throw new Error(`${name}: unsupported TypeScript syntax at ${token ?? 'end of file'}`);
    }
    while (peek() === '[' && tokens[at + 1] === ']') {
      at += 2;
      type = { k: 'array', of: type };
    }
    return type;
  }
  function union() {
    if (peek() === '|') at++;
    const members = [primary()];
    while (peek() === '|') {
      at++;
      members.push(primary());
    }
    if (peek() === '&') throw new Error(`${name}: unsupported intersection type`);
    return members.length === 1 ? members[0] : { k: 'union', members };
  }
  if (match[1] === 'interface') return members();
  expect('=');
  return union();
}

function formatTs(type) {
  switch (type.k) {
    case 'ref': return type.name;
    case 'literal': return JSON.stringify(type.value);
    case 'array': return `${['union'].includes(type.of.k) ? `(${formatTs(type.of)})` : formatTs(type.of)}[]`;
    case 'tuple': return `[${type.items.map(formatTs).join(', ')}]`;
    case 'union': return type.members.map(formatTs).join(' | ');
    case 'object': return `{ ${type.fields.map((f) => `${f.name}${f.optional ? '?' : ''}: ${formatTs(f.type)}`).join('; ')} }`;
    default: throw new Error(`unknown TS type ${JSON.stringify(type)}`);
  }
}

// ---------------------------------------------------------------------------
// Rust type -> expected TS type

const numeric = /^(?:[iu](?:8|16|32|64|128|size)|f32|f64)$/;
const tsNames = new Map([['WasmSpan', 'Span']]);
const referenced = new Set();

function expectedTs(type) {
  if (type.tuple) return { k: 'tuple', items: type.tuple.map(expectedTs) };
  const { name, args } = type;
  if (name === 'Box') return expectedTs(args[0]);
  if (name === 'Vec') return { k: 'array', of: expectedTs(args[0]) };
  if (name === 'Option') return { k: 'union', members: [expectedTs(args[0]), { k: 'ref', name: 'undefined' }] };
  if (name === 'String' || name === 'str' || name === 'char') return { k: 'ref', name: 'string' };
  if (name === 'bool') return { k: 'ref', name: 'boolean' };
  if (numeric.test(name)) return { k: 'ref', name: 'number' };
  const ts = tsNames.get(name) ?? name;
  referenced.add(ts);
  return { k: 'ref', name: ts };
}

/** Remove `undefined` and `null` from a union, reporting which were there. */
function withoutEmpty(type) {
  const all = type.k === 'union' ? type.members : [type];
  const is = (member, name) => member.k === 'ref' && member.name === name;
  const members = all.filter((m) => !is(m, 'undefined') && !is(m, 'null'));
  return {
    type: members.length === 1 ? members[0] : { k: 'union', members },
    undefined: all.some((m) => is(m, 'undefined')),
    null: all.some((m) => is(m, 'null')),
  };
}

/**
 * Compare struct-like fields. On an output type (`input` false), which
 * serde-wasm-bindgen serializes, an empty `Option` is `undefined` and never
 * `null`: a field serde skips when empty must be optional, and an `Option`
 * it does not skip is a present key that must admit `undefined` (`x: T |
 * undefined` or `x?: T | undefined`, which `exactOptionalPropertyTypes`
 * needs). Other fields must be required. On an input type the caller may
 * omit an `Option` or pass `undefined` or `null`. A field whose Rust type is a unit-only enum may
 * name the enum's declaration or spell its strings inline. `overrides` gives
 * `{ alias, values }` for a field whose Rust type is a plain string that holds
 * one of `values`; the declaration may name `alias` or spell them inline.
 */
function compareFields(where, rustFields, tsType, overrides = {}, { input = false } = {}) {
  if (tsType?.k !== 'object') {
    fail(`${where}: declared as ${tsType ? formatTs(tsType) : '(nothing)'}, expected an object`);
    return;
  }
  const declared = new Map(tsType.fields.map((field) => [field.name, field]));
  const expected = new Set(rustFields.map((field) => field.name));
  for (const field of rustFields) {
    const ts = declared.get(field.name);
    if (!ts) {
      fail(`${where}: missing field \`${field.name}\` (Rust ${field.type.name ?? 'tuple'})`);
      continue;
    }
    const isOption = field.type.name === 'Option';
    const inner = isOption ? field.type.args[0] : field.type;
    const { type: got, undefined: hasUndefined, null: hasNull } = withoutEmpty(ts.type);
    const empty = hasUndefined || hasNull;
    const override = overrides[field.name];
    const want = override ? { k: 'ref', name: override.alias } : expectedTs(inner);
    const strings = override?.values ?? unitVariants(want);
    if (strings && got.k !== 'ref') {
      compareLiterals(`${where}.${field.name}`, strings, got);
      if (!override) inlined.add(want.name);
    } else if (formatTs(got) !== formatTs(want)) {
      fail(`${where}.${field.name}: declared ${formatTs(ts.type)}, Rust serializes ${formatTs(want)}${isOption ? ' (optional)' : ''}`);
    } else if (override && !isDeclared(override.alias)) {
      fail(`wasm/mathema.d.ts: missing declaration for ${override.alias}`);
    }
    const at = `${where}.${field.name}`;
    if (!input && hasNull) fail(`${at}: serde-wasm-bindgen writes an empty Option as undefined, never null`);
    if (isOption && input && !ts.optional && !empty) fail(`${at}: an Option input must be optional or accept undefined`);
    if (isOption && !input && field.skipped && !ts.optional) fail(`${at}: serde omits it when empty, so it must be optional`);
    if (isOption && !input && !field.skipped && !hasUndefined) {
      fail(`${at}: the key is always present and undefined when empty, so it must include | undefined`);
    }
    if (!isOption && field.skipped && !ts.optional) fail(`${where}.${field.name}: serde omits it when empty, so it must be optional`);
    if (!isOption && !field.skipped && (ts.optional || empty)) fail(`${where}.${field.name}: Rust always serializes it, so it must be required`);
  }
  for (const name of declared.keys()) {
    if (!expected.has(name)) fail(`${where}: extra field \`${name}\` not in Rust`);
  }
}

/** The variant names of a Rust enum without data, or undefined. */
function unitVariants(type) {
  const item = type.k === 'ref' ? rust.get(type.name) : undefined;
  if (item?.kind !== 'enum' || item.members.some((member) => member.items || member.fields)) return undefined;
  return item.members.map((member) => member.name);
}

const inlined = new Set();

function compareEnum(where, item, tsType) {
  const declared = new Map();
  for (const member of tsType?.k === 'union' ? tsType.members : tsType ? [tsType] : []) {
    if (member.k === 'literal') declared.set(member.value, { unit: true });
    else if (member.k === 'object' && member.fields.length === 1) declared.set(member.fields[0].name, { payload: member.fields[0].type });
    else fail(`${where}: unexpected union member ${formatTs(member)}`);
  }
  const expected = new Set(item.members.map((member) => member.name));
  for (const variant of item.members) {
    const ts = declared.get(variant.name);
    if (!ts) {
      fail(`${where}: missing variant \`${variant.name}\``);
      continue;
    }
    if (!variant.items && !variant.fields) {
      if (!ts.unit) fail(`${where}.${variant.name}: Rust unit variant must be declared as "${variant.name}"`);
    } else if (ts.unit) {
      fail(`${where}.${variant.name}: Rust variant carries data but is declared as a string`);
    } else if (variant.fields) {
      compareFields(`${where}.${variant.name}`, variant.fields, ts.payload);
    } else {
      const want = variant.items.length === 1 ? expectedTs(variant.items[0]) : { k: 'tuple', items: variant.items.map(expectedTs) };
      if (formatTs(ts.payload) !== formatTs(want)) {
        fail(`${where}.${variant.name}: declared ${formatTs(ts.payload)}, Rust serializes ${formatTs(want)}`);
      }
    }
  }
  for (const name of declared.keys()) {
    if (!expected.has(name)) fail(`${where}: extra variant \`${name}\` not in Rust`);
  }
}

function compareLiterals(where, values, tsType) {
  const declared = (tsType?.k === 'union' ? tsType.members : tsType ? [tsType] : []).map((member) =>
    member.k === 'literal' ? member.value : (fail(`${where}: unexpected member ${formatTs(member)}`), undefined));
  for (const value of values) if (!declared.includes(value)) fail(`${where}: missing "${value}"`);
  for (const value of declared) if (value !== undefined && !values.includes(value)) fail(`${where}: extra "${value}" not in Rust`);
}

const parsedDeclarations = new Map();
/** Parse a declaration once, recording a parse error as a failure. */
function parsed(text, label, name) {
  const key = `${label}\0${name}`;
  if (!parsedDeclarations.has(key)) {
    let entry;
    try {
      entry = { type: tsDeclaration(text, name) };
    } catch (error) {
      fail(`${label}: could not parse ${name}: ${error.message}`);
      entry = { error };
    }
    parsedDeclarations.set(key, entry);
  }
  return parsedDeclarations.get(key);
}
const isDeclared = (name) => {
  const entry = parsed(shared, 'wasm/mathema.d.ts', name);
  return entry.type !== undefined || entry.error !== undefined;
};
function declaration(name) {
  const entry = parsed(shared, 'wasm/mathema.d.ts', name);
  if (!entry.type && !entry.error) fail(`wasm/mathema.d.ts: missing declaration for ${name}`);
  return entry.type;
}

const reported = new Set();
/** A parsed Rust item, failing once for each serde key it does not model. */
function rustItem(items, name) {
  const item = items.get(name);
  if (!item) throw new Error(`could not find Rust type ${name}`);
  if (!reported.has(item)) {
    reported.add(item);
    for (const key of item.unsupported) fail(`${item.file}: unsupported serde attribute ${key}`);
  }
  return item;
}

const checked = new Set();
function compareRustType(name, item = rust.get(name)) {
  if (checked.has(name)) return;
  checked.add(name);
  if (!item) {
    fail(`no Rust declaration found for ${name}`);
    return;
  }
  rustItem(rust, name);
  const type = declaration(name);
  if (!type) return;
  if (item.kind === 'struct') compareFields(name, item.members, type);
  else compareEnum(name, item, type);
}

// The AST, starting from `toAst()`'s result and following every field type.
compareRustType('MathExpr');
for (
  let pending;
  (pending = [...referenced].filter((name) => !checked.has(name) && rust.has(name) && (isDeclared(name) || !inlined.has(name)))).length;
) {
  for (const name of pending) compareRustType(name);
}
for (const name of inlined) if (!isDeclared(name)) checked.add(name);

// Diagnostics: the binding's `WasmDiagnostic` spells three enums as strings.
const kindVariants = rustItem(errorItems, 'DiagnosticKind').members.map((member) => member.name);
const codeStrings = stringMethod(rustText.error, 'DiagnosticCode', 'as_str');
const phaseStrings = stringMethod(rustText.error, 'DiagnosticPhase', 'as_str');
for (const [type, strings] of [['DiagnosticCode', codeStrings], ['DiagnosticPhase', phaseStrings]]) {
  const variants = rustItem(errorItems, type).members.map((member) => member.rust);
  const unmapped = variants.filter((variant) => !strings.has(variant));
  if (unmapped.length) fail(`${type}::as_str does not spell ${unmapped.join(', ')}`);
}
const fromRecord = /DiagnosticKind::(\w+)\s*=>\s*"(\w+)"/g;
for (const [, variant, spelling] of rustText.converter.matchAll(fromRecord)) {
  if (variant !== spelling) fail(`WasmDiagnostic spells DiagnosticKind::${variant} as "${spelling}"`);
}
const diagnosticStrings = {
  kind: { alias: 'DiagnosticKind', values: kindVariants },
  code: { alias: 'DiagnosticCode', values: [...codeStrings.values()] },
  phase: { alias: 'DiagnosticPhase', values: [...phaseStrings.values()] },
};
for (const { alias, values } of Object.values(diagnosticStrings)) {
  checked.add(alias);
  if (isDeclared(alias)) compareLiterals(alias, values, declaration(alias));
}
checked.add('Diagnostic');
compareFields('Diagnostic', rustItem(converterItems, 'WasmDiagnostic').members, declaration('Diagnostic'), diagnosticStrings);
checked.add('Span');
compareFields('Span', rustItem(converterItems, 'WasmSpan').members, declaration('Span'));
compareFields('Span (crate::Span)', rustItem(errorItems, 'Span').members, declaration('Span'));

// Binding option objects.
checked.add('ReaderLimits');
compareFields(
  'ReaderLimits',
  rustItem(converterItems, 'ReaderLimit').members.map(({ name }) => ({
    name,
    type: { name: 'Option', args: [{ name: 'u32', args: [] }] },
    skipped: true,
  })),
  declaration('ReaderLimits'),
  {},
  { input: true },
);
checked.add('SvgOutputLimits');
compareFields('SvgOutputLimits', rustItem(converterItems, 'SvgOutputLimits').members, declaration('SvgOutputLimits'), {}, { input: true });
checked.add('MathmlOptions');
const bindingProfile = rustItem(converterItems, 'MathmlOutputProfile');
const profileStrings = bindingProfile.members.map((member) => member.name);
compareFields(
  'MathmlOptions',
  rustItem(converterItems, 'MathmlOption').members.map(({ name }) => ({
    name,
    type: { name: 'Option', args: [{ name: 'MathmlOutputProfile', args: [] }] },
    skipped: true,
  })),
  declaration('MathmlOptions'),
  {
    profile: { alias: 'MathmlProfile', values: profileStrings },
  },
  { input: true },
);
checked.add('MathmlProfile');
if (isDeclared('MathmlProfile')) compareLiterals('MathmlProfile', profileStrings, declaration('MathmlProfile'));
const nativeProfiles = rustItem(mathmlItems, 'MathmlProfile').members.map((member) => member.name).sort();
const bindingProfiles = bindingProfile.members.map((member) => member.rust).sort();
if (nativeProfiles.join() !== bindingProfiles.join()) {
  fail(`the binding's MathML profiles (${bindingProfiles.join(', ')}) differ from crate::MathmlProfile (${nativeProfiles.join(', ')})`);
}

// Every declaration in the shared file must mirror a Rust type.
for (const [, name] of shared.matchAll(/export\s+(?:interface|type)\s+(\w+)/g)) {
  if (!checked.has(name)) fail(`wasm/mathema.d.ts: ${name} does not mirror a checked Rust type`);
}
for (const name of referenced) {
  if (!checked.has(name)) fail(`a Rust field refers to ${name}, which has no checked declaration`);
}

// ---------------------------------------------------------------------------
// Generated declaration

// wasm-bindgen re-indents the embedded section, so compare parsed shapes.
for (const [, name] of shared.matchAll(/export\s+(?:interface|type)\s+(\w+)/g)) {
  const { type: embedded, error } = parsed(generated, 'generated declaration', name);
  const own = parsed(shared, 'wasm/mathema.d.ts', name).type;
  if (error || !own) continue;
  if (!embedded) fail(`generated declaration does not embed ${name} from wasm/mathema.d.ts`);
  else if (formatTs(embedded) !== formatTs(own)) fail(`generated ${name} differs from wasm/mathema.d.ts`);
}
for (const signature of [
  'configure(limits: ReaderLimits | null): void;',
  'toSvgWithLimits(options: SvgOutputLimits): string;',
  'toSvgTextWithLimits(options: SvgOutputLimits): string;',
  'toMathml(options?: MathmlOptions | null): string;',
  'toAst(): MathExpr;',
  'diagnosticsStructured(): Diagnostic[];',
  'diagnosticsFor(target: string, mathml?: MathmlOptions | null): Diagnostic[];',
  'parseAsync(input: string): Promise<ParsedMath>;',
]) {
  if (!generated.includes(signature)) fail(`generated declaration is missing required signature: ${signature}`);
}
if (generated.includes('toAst(): any;') || generated.includes('parseAsync(input: string): Promise<any>;')) {
  fail('generated declaration regressed to an untyped AST or async result');
}

if (errors.length) {
  console.error(`declaration check failed (${errors.length}):\n${errors.map((e) => `  - ${e}`).join('\n')}`);
  process.exit(1);
}
console.log(`checked ${checked.size} declarations against the Rust source in ${resolve(generatedPath)}`);
