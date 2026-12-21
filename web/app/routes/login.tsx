import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { useNavigate } from "react-router";

import { ThemeMenu } from "~/components/theme-menu";
import { Button } from "~/components/ui/button";
import { Card, CardContent, CardDescription, CardFooter, CardHeader, CardTitle } from "~/components/ui/card";
import { Field, FieldDescription, FieldError, FieldGroup, FieldLabel } from "~/components/ui/field";
import { Input } from "~/components/ui/input";
import { Spinner } from "~/components/ui/spinner";
import { isUnauthorized, request, sentence } from "~/lib/api";
import { focusFirst } from "~/lib/checks";

// Signing in sends the admin password once; the core keeps it in a cookie that the app cannot read.
export default function Login() {
  const queryClient = useQueryClient();
  const navigate = useNavigate();
  const [password, setPassword] = useState("");
  const [missing, setMissing] = useState(false);
  const login = useMutation({
    mutationFn: (password: string) => request("POST", "/api/session", { password }),
    onSuccess: () => {
      queryClient.clear();
      void navigate("/instances", { replace: true });
    },
    onError: () => focusFirst(["password"]),
  });

  function submit(event: React.FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (password.trim() === "") {
      setMissing(true);
      focusFirst(["password"]);
      return;
    }
    login.mutate(password.trim());
  }

  // The field takes the cursor with a mouse, where no on-screen keyboard
  // would cover the page.
  const fine = matchMedia("(pointer: fine)").matches;
  let error = "";
  if (missing) error = "Paste the admin password.";
  else if (isUnauthorized(login.error)) error = "That is not the admin password.";
  else if (login.error) error = sentence(login.error);

  return (
    <main className="relative flex min-h-svh items-center justify-center p-4">
      <title>Sign in</title>
      <div className="absolute top-2 right-2">
        <ThemeMenu />
      </div>
      <Card className="w-full max-w-sm">
        <CardHeader>
          <CardTitle className="text-base">Sign in</CardTitle>
          <CardDescription>Sign in with the panel's admin password.</CardDescription>
        </CardHeader>
        <CardContent>
          <form id="login" noValidate onSubmit={submit}>
            <FieldGroup>
              <Field data-invalid={error !== "" || undefined}>
                <FieldLabel htmlFor="password">Admin password</FieldLabel>
                <Input
                  id="password"
                  name="password"
                  type="password"
                  autoComplete="current-password"
                  autoFocus={fine}
                  value={password}
                  aria-invalid={error !== "" || undefined}
                  onChange={(event) => {
                    setPassword(event.target.value);
                    setMissing(false);
                    login.reset();
                  }}
                />
                <FieldError>{error}</FieldError>
                <FieldDescription>
                  The password was shown once, by the core's install script. <code>core reset-password</code> on the core's machine makes a new
                  one.
                </FieldDescription>
              </Field>
            </FieldGroup>
          </form>
        </CardContent>
        <CardFooter>
          <Button type="submit" form="login" className="w-full" disabled={login.isPending}>
            {login.isPending && <Spinner data-icon="inline-start" />}
            {login.isPending ? "Signing in…" : "Sign in"}
          </Button>
        </CardFooter>
      </Card>
    </main>
  );
}
