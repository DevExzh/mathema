// Compile-time checks of the generated declaration (`wasm/pkg/mathema.d.ts`).
// `bun run check` in web/ type-checks this file after `bun run wasm`; it is
// never executed. `smoke.mjs` checks the same values at run time.

import type {
  Diagnostic,
  DiagnosticCode,
  MathExpr,
  MathmlOptions,
  MathmlProfile,
  ParsedMath,
} from './pkg/mathema.js';

// toAst() of `<math><mo stretchy="true">(</mo></math>`.
export const stretchy: MathExpr = {
  nodes: [{ Attributed: { attrs: { stretchy: true }, content: { Symbol: ['Open', '('] } } }],
  display: 'Block',
};

export const codes: DiagnosticCode[] = ['render_downscaled', 'render_color_fallback'];
export const profiles: MathmlProfile[] = ['round-trip', 'standard'];

export function outputs(parsed: ParsedMath): [string, string, string, Diagnostic[]] {
  const options: MathmlOptions = { profile: 'standard' };
  // @ts-expect-error profiles are lower-case
  parsed.toMathml({ profile: 'Standard' });
  return [
    parsed.toMathml(),
    parsed.toMathml(options),
    parsed.toMathml({ profile: null }),
    parsed.diagnosticsFor('mathml', options),
  ];
}
