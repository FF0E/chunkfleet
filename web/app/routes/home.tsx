import { redirect } from "react-router";

// The panel's address leads to the instances.
export function clientLoader() {
  return redirect("/instances");
}

export default function Home() {
  return null;
}
