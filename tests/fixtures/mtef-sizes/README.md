# Nested MTEF sizes

The test `nested_sizes_settle_after_one_rewrite` in
`tests/typesetting_fixtures.rs` reads these 16 inputs leniently and checks
that writing MTEF 3 and 5 settles after one rewrite. The size tests for
other formats use the inputs that read strictly. The fuzzer found the
first ten and last two inputs. Mathema wrote `11.bin` to `14.bin`.
None is a document.

## `01.bin` to `10.bin`

Fuzzer mutations. The fuzzer started from the fixtures in `../mtef` and its
own corpus, which is not kept, so the exact seed of each file is not
recorded; the longest run of bytes each shares with any fixture in `../mtef`
or `../mtef-writer` is 14 to 63 bytes.

## `11.bin` to `13.bin`

Written for this project by mathema's MTEF writer from the MathML below, then
edited by appending the four bytes `ff ff ff ff` after the final `END`. The
edit makes each file fail in Strict mode (`4 bytes of data follow the end of
the equation`) and read with that warning in Lenient mode, as the fuzzer
inputs they replace did; without it the size-route tests would read them too.
The CLI writes MTEF as hexadecimal text:

```sh
mathema convert -t mtef 11.mml | xxd -r -p > 11.bin
printf '\377\377\377\377' >> 11.bin
```

The writer warns that it approximates or drops some of these sizes and styles;
what it writes is the fixture. They were made with the writer at commit
`428402f8`; a later writer may write different bytes.

### `11.mml`

A two-row matrix: coloured and sized letters, a sum with a sized lower limit, a sized double prime on a sized letter, a sized subscript inside brackets and a percentage size inside parentheses.

```xml
<math><mtable><mtr><mtd><mi mathsize="9pt" mathcolor="#000083">m</mi><mo>=</mo><munder><mo>∑</mo><mi mathsize="7pt">k</mi></munder><msup><mi mathsize="10pt">L</mi><mi mathsize="6pt">″</mi></msup></mtd></mtr><mtr><mtd><mrow><mo>[</mo><msub><mi mathsize="14pt">x</mi><mn mathsize="8pt">2</mn></msub><mo>]</mo></mrow><mrow><mo>(</mo><mi mathsize="150%">y</mi><mo>)</mo></mrow></mtd></mtr></mtable></math>
```

### `12.mml`

A right-aligned matrix: a sized function name with a sized under-limit, a sum whose limits hold sized letters and digits, a sized prime in a sub-superscript, and sized text in a subscript.

```xml
<math><mtable columnalign="right"><mtr><mtd><munder><mi mathsize="11pt">min</mi><mrow><mi mathsize="7pt">k</mi><mo>∈</mo><mi mathsize="70%">K</mi></mrow></munder><munderover><mo>∑</mo><mrow><mi>j</mi><mo>=</mo><mn mathsize="6pt">1</mn></mrow><mi mathsize="9pt">n</mi></munderover><msubsup><mi mathsize="13pt">a</mi><mi mathsize="7pt">j</mi><mo>′</mo></msubsup></mtd></mtr><mtr><mtd><mi>n</mi><msub><mi mathsize="9pt">j</mi><mtext mathsize="6pt">max</mtext></msub></mtd></mtr></mtable></math>
```

### `13.mml`

Parentheses as the base of an operator with limits: a sized double prime below, and above it brackets holding sized scripts on a sized letter, a sized superscript in parentheses and a sized over-script on `=`; then an integral with a sized prime as its limit and sized primes and letters in its body.

```xml
<math><munderover><mrow><mo>(</mo><mi mathsize="14pt" mathcolor="#000083">O</mi><mo>)</mo></mrow><mrow><mi mathsize="7pt">″</mi></mrow><mrow><mo>[</mo><munder><mrow><msubsup><mi mathsize="10pt">y</mi><mi mathsize="6pt">i</mi><mrow><mo>(</mo><mi mathsize="5pt">s</mi><mo>)</mo></mrow></msubsup></mrow><mrow><mover><mo>=</mo><mi mathsize="8pt">x</mi></mover></mrow></munder><mo>]</mo></mrow></munderover><msub><mo>∫</mo><mi mathsize="6pt">′</mi></msub><mrow><msup><mi mathsize="12pt" mathcolor="#000083">l</mi><mi mathsize="7pt">′</mi></msup><mi>d</mi><mi mathsize="9pt">t</mi></mrow></math>
```

## `14.bin`

Written by mathema's MTEF writer from the MathML below, with one byte edited:
the selector of the superscript template (`03 00 1c 00 00`, `tmSUP`) is
changed from `1c` to `60`, a selector MTEF 5 does not define. Strict mode
rejects it (`unknown MTEF 5 template: selector 96`); Lenient mode keeps the
template's slots without it, so the double prime becomes a sized operator
after `L` rather than its superscript. Writing that makes the prime a
superscript again at a script size, and the reread size differs from the
written one, so, unlike `11.bin` to `13.bin`, this file needs the second
rewrite in MTEF 3 and 5 before it settles, as the fuzzer inputs do.

```sh
mathema convert -t mtef 14.mml | xxd -r -p > 14.bin
printf '\x60' | dd of=14.bin bs=1 seek=206 conv=notrunc   # byte 0xce
```

Made with the writer at commit `1c16bc4d`.

### `14.mml`

```xml
<math><msup><mi mathsize="10pt">L</mi><mi mathsize="6pt">″</mi></msup><mi>x</mi></math>
```

## `15.bin` and `16.bin`

These are the original `fuzz_mtef` inputs 4d56dd4f and a33f53ae
respectively (SHA-1 prefixes). Each needs lenient reading. When an empty
structure disappears, a sum or circled dot with its own size becomes
adjacent to a new operand. Giving the sign's size to the whole expression
used to move the size records between the second and third writes.
