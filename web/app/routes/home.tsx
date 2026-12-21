import { redirect } from "react-router";

// The panel opens on the running servers.
export function clientLoader() {
  return redirect("/instances");
}

export default function Home() {
  return null;
}
