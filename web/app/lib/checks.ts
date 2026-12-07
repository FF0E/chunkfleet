// Checks of form fields before they go to the panel, which checks them again
// by the same rules. Each says what is wrong, or nothing.

const nameRule = /^[a-z][a-z0-9]*(-[a-z0-9]+)*$/;

// nameProblem checks a machine's or a component's name by the blueprints'
// rule for names.
export function nameProblem(name: string, example: string) {
  if (name === "") return `Give it a name, such as ${example}.`;
  if (name.length > 32 || !nameRule.test(name)) {
    return `Use lowercase words joined by hyphens, at most 32 characters, such as ${example}.`;
  }
}

// componentNameProblem also refuses a name that ends in a number, which could
// clash with the name of another component's instance, such as smp-2.
export function componentNameProblem(name: string) {
  return (
    nameProblem(name, "smp") ??
    (/-[0-9]+$/.test(name) ? "End the name in a word: its instances get its name and a number, such as smp-1." : undefined)
  );
}

// numberProblem checks a field for a whole number from min to max.
export function numberProblem(value: string, min: number, max = Number.MAX_SAFE_INTEGER) {
  if (value.trim() === "") return "Fill in a whole number.";
  const n = Number(value);
  if (!Number.isInteger(n) || n < min || n > max) {
    return max === Number.MAX_SAFE_INTEGER ? `Use a whole number from ${min} up.` : `Use a whole number from ${min} to ${max}.`;
  }
}

// portProblem checks a port, which may stay empty for the panel's default.
export function portProblem(value: string) {
  return value.trim() === "" ? undefined : numberProblem(value, 1, 65535);
}

// focusFirst puts the cursor in the first field with a problem, after a form
// refused to send. Each entry is a field's id, or nothing for a field without
// a problem.
export function focusFirst(ids: (string | false | undefined)[]) {
  const id = ids.find(Boolean);
  if (id) document.getElementById(id)?.focus();
}
