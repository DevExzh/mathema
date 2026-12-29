# CLI guide

[Back to README](../README.md)

The command-line tool is behind the `cli` feature, so library users do not
build its dependencies:

```sh
cargo install mathema --locked --features cli,raster   # or --features cli,render for SVG only
cargo build --release --features cli,raster   # from a checkout
```

## Examples

```sh
# Convert between text formats
mathema convert -f latex -t mathml "x^2"
echo "x^2" | mathema convert -f latex -t omml

# Read a raw MTEF or Equation Native stream from a file or stdin
mathema convert -f mtef --mtef-binary -t latex equation.bin
cat equation.bin | mathema convert -f mtef --mtef-binary -t mathml

# Keep conversion output on stdout; conversion warnings are shown on stderr
mathema convert -f latex -t unicodemath "\\colorbox{red}{$x$}"
# Select the host dialect when writing OMML (`pure`, `word`, or `drawing`)
mathema convert -f latex -t omml --omml-dialect word "\\color{red}{x}"
# Write operators for Word's spacing, not boxes that keep TeX atom classes
# (the default of the `word` and `drawing` dialects)
mathema convert -f latex -t omml --omml-atom-boxes omit "{}+x"
# Add informational diagnostics too (and recover where possible)
mathema convert --lenient --diagnostics -f latex -t unicodemath "\\colorbox{red}{$x$}"
# Discard every color of the input
mathema convert --ignore-color -f latex -t mathml "\\color{red}{x}"

# Render to SVG, PNG, or JPEG
mathema render -f latex "x^2"                              # standalone SVG to stdout
mathema render -f latex --svg-mode text "x^2"              # explicit client-font SVG text
mathema render -f latex --format png -o out.png "x^2"      # PNG (requires raster)
mathema render -f latex --format jpeg -o out.jpeg "x^2"    # JPEG (requires raster)
mathema render -f latex --font-size 24 --color black "x^2" # custom options
mathema render -f latex --format png --png-compression 6:none -o out.png "x^2" # smaller PNG

# Validate input
mathema validate -f latex "x^2"
mathema validate --lenient -f latex "\\unknowncommand{x}"

# Batch processing (pass multiple files)
mathema convert -t mathml -o out/ *.tex
mathema render --format png -o out/ *.tex
```

Format names: `latex` (`tex`), `mathml` (`mml`), `omml`, `mtef`,
`unicodemath` (`um`), `svg`, `png`, `jpeg` (`jpg`).

Other options are covered elsewhere:
[LaTeX output profile](latex-output.md#pdflatex-profile),
[SVG metadata](rendering.md#svg-metadata),
[scaling](rendering.md#raster-size) and
[output limits](limits.md#output-budgets).

## Inputs

The `--from` / `-f` flag is optional; the format is auto-detected from file extension or content when omitted.
A single argument is read as a file when one of that name exists, and as an
expression otherwise. An argument that looks like a path but names no file is
an error rather than an expression: it starts with `./`, `../` or `~/`, has a
file extension such as `.tex` or `.mml`, is an absolute path with at least two
components such as `/data/eq`, or sits in an existing directory and contains no
whitespace. Two kinds of missing path are therefore still read as expressions:
an absolute path with a single component (`/no_such_file`, which is also valid
LaTeX), and a relative path without an extension that contains whitespace
(`here/no such file`). Pass `--inline` to convert any argument as an
expression. A bare word such as `x2` is still read as an expression when no
file of that name exists.

A lone `-` reads stdin (`mathema convert -t mathml - < eq.tex`), and `-o -`
writes to stdout. To convert the expression `-` itself, pass `--inline -`; to
read a file named `-`, write `./-`. A `-` among several inputs, or `-o -` with
several inputs, is an error.

### MTEF input

MTEF file arguments are treated as UTF-8 hex text by default. Pass
`--mtef-binary` (or its `--binary` alias) to read raw MTEF bytes, including an
OLE `Equation Native` header or a whole OLE object such as a `.docx`'s
`oleObject1.bin`. The flag implies `--from mtef`, though an
explicit `--from` may still be used. The binary mode accepts files and stdin,
including streams that are not valid UTF-8. File and stdin reads are bounded
by the library's configured input-size limit before parsing starts.

## Outputs

`-o <dir>` with a single input writes `<dir>/<stem>.<ext>` (`formula.<ext>` for
an expression or stdin). Before anything is written, every output is checked:

- none may be an input (the same path, a symbolic or hard link to it, or the
  file stdin is redirected from);
- each must be a writable regular file or not exist yet, in a directory the
  user may create files in; a FIFO, socket or device is accepted only as the
  one output of a single-input run (such as `-o /dev/stdout`), never in a
  batch;
- its file name must fit in 255 bytes, and no file may stand where a parent
  directory is needed;
- no two outputs of a batch may be the same file (`a/x.tex` and `b/x.tex` with
  `-o out/`, or two names linked to one file), and no output may be the
  directory another output needs. Names that differ only in case or Unicode
  normalization (`Straße` and `STRASSE`, composed and decomposed `é`) count as
  the same file on every file system, since a case- or
  normalization-insensitive one would make them one; such a batch is refused
  with exit code 73. Planning reads the file system but changes nothing.

Each output is then written to a temporary file in its destination directory,
created with the destination's permissions (or the default ones for a new
file) before any data is written, and renamed over the destination only after
every input has converted. A failed conversion or write before that point
(exit code 65 or 74, a full disk, a file-size limit) therefore leaves existing
files as they were and writes no output, and output directories the run
created are removed again. On SIGINT, SIGTERM or SIGHUP the CLI removes its
temporary files and the empty directories it created, then ends by that
signal (a shell reports 130, 143 or 129, and a shell loop stops as it would
for any program). A signal the CLI was started with ignored, as under `nohup`,
stays ignored. Each rename is atomic, but a batch is not: outputs already
renamed when a later rename fails (exit code 74) or a signal arrives stay in
place. SIGKILL, or a SIGXFSZ whose default action
is not ignored, can leave a `.mathema-<pid>-<n>.tmp` file behind. On Windows
an interrupted run may leave its temporary files.

Outputs are replaced, not rewritten in place: an existing output becomes a new
file with the old permission bits, so another hard link to it keeps the old
contents, and extended attributes, ACLs and ownership are not carried over.
A symbolic link given as an output is followed, and the file it points to is
replaced. A FIFO, socket or device given as the single output is written in
place. Hard links and stdin are compared by file identity on Unix and Windows.
The check cannot see a file created or linked by another program while the
run is in progress.

`render --format png|jpeg` refuses to write image bytes to a terminal, through
stdout or an explicit `-o /dev/stdout`; give `-o <file>`, redirect stdout, or
pass `--force`. A batch writes only regular files, so its images never reach a
terminal, with or without `--force`.

## Exit codes

Exit codes follow sysexits(3):

| Code | Meaning |
|---|---|
| 0 | success |
| 2 | invalid command-line arguments |
| 64 | unsupported option combination, undetectable format, or image output to a terminal |
| 65 | the input is invalid or exceeds a limit |
| 66 | an input file does not exist |
| 70 | rendering failed |
| 73 | an output would overwrite an input or another output, or cannot be a regular file; nothing was written |
| 74 | reading or writing a file failed; no output was changed, unless the failure came while renaming outputs into place, when those already renamed stay |
