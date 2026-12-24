import type { FieldSpec } from "~/lib/types";

// fieldProblem checks a value against the core's own description of the field, by the same rules as
// crates/core/src/fields.rs, so a form says what is wrong before it sends anything.
export function fieldProblem(field: FieldSpec, value: string): string | undefined {
  const v = value.trim();
  if (v === "") return field.required ? "Fill this in." : undefined;
  const range = field.min !== null && field.max !== null ? ` from ${field.min} to ${field.max}` : "";
  const outside = (n: number) => (field.min !== null && n < field.min) || (field.max !== null && n > field.max);
  switch (field.kind) {
    case "number": {
      const whole = field.step === null || Number.isInteger(field.step);
      const n = Number(v);
      if (!Number.isFinite(n) || (whole && !Number.isInteger(n)) || outside(n))
        return `Use a ${whole ? "whole number" : "number"}${range}.`;
      return undefined;
    }
    case "size": {
      const size = /^(\d+)\s*([GgMm]?)$/.exec(v);
      if (!size) return "Write a size such as 4G or 1536M.";
      if (outside(Number(size[1]) * (size[2]?.toUpperCase() === "G" ? 1024 : 1))) return `Use a size${range} MB.`;
      return undefined;
    }
    default:
      return undefined;
  }
}
