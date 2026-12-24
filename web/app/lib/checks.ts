// Checks of form fields before they go to the core, which checks them again by the same rules. Each
// says what is wrong, or nothing.

const nameRule = /^[a-z][a-z0-9]*(-[a-z0-9]+)*$/;

// nameProblem checks a node's name by the rule for names.
export function nameProblem(name: string, example: string) {
  if (name === "") return `Give it a name, such as ${example}.`;
  if (name.length > 32 || !nameRule.test(name)) {
    return `Use lowercase words joined by hyphens, at most 32 characters, such as ${example}.`;
  }
}

// numberProblem checks a field for a whole number from min to max.
export function numberProblem(value: string, min: number, max = Number.MAX_SAFE_INTEGER) {
  if (value.trim() === "") return "Fill in a whole number.";
  const n = Number(value);
  if (!Number.isInteger(n) || n < min || n > max) {
    return max === Number.MAX_SAFE_INTEGER
      ? `Use a whole number from ${min} up.`
      : `Use a whole number from ${min} to ${max}.`;
  }
}

// addressProblem checks an address that starts with https:// or http://, which may stay empty.
export function addressProblem(value: string) {
  const v = value.trim();
  if (v === "") return undefined;
  if (!/^https?:\/\/[^\s/]+$/.test(v.replace(/\/+$/, "")))
    return "Use an address such as https://machines.example.net, without a path.";
}

// ipProblem checks an IP address.
export function ipProblem(value: string) {
  const v = value.trim();
  const v4 = /^(25[0-5]|2[0-4]\d|1?\d?\d)(\.(25[0-5]|2[0-4]\d|1?\d?\d)){3}$/;
  if (!v4.test(v) && !(v.includes(":") && /^[0-9a-fA-F:.]+$/.test(v)))
    return "Use an IP address of the node, such as 10.0.0.2 or 127.0.0.1.";
}

// placeholderProblem checks a network value's name, which becomes a placeholder.
export function placeholderProblem(name: string) {
  if (!/^[A-Z][A-Z0-9_]*$/.test(name)) return "Use capital letters, digits and underscores, such as PG_HOST.";
}

// focusFirst puts the cursor in the first field with a problem, after a form refused to send.
export function focusFirst(ids: (string | false | undefined)[]) {
  const id = ids.find(Boolean);
  if (id) document.getElementById(id)?.focus();
}
