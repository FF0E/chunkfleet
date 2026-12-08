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

// Login sends the admin token once; the panel keeps it in a cookie that the
// app cannot read.
export default function Login() {
  const queryClient = useQueryClient();
  const navigate = useNavigate();
  const [token, setToken] = useState("");
  const [missing, setMissing] = useState(false);
  const login = useMutation({
    mutationFn: (token: string) => request("POST", "/v1/session", { token }),
    onSuccess: () => {
      queryClient.clear();
      navigate("/instances", { replace: true });
    },
    onError: () => focusFirst(["token"]),
  });

  function submit(event: React.FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (token.trim() === "") {
      setMissing(true);
      focusFirst(["token"]);
      return;
    }
    login.mutate(token.trim());
  }

  // The field takes the cursor with a mouse, where no on-screen keyboard
  // would cover the page.
  const fine = matchMedia("(pointer: fine)").matches;
  let error = "";
  if (missing) error = "Paste the admin token.";
  else if (isUnauthorized(login.error)) error = "That is not the admin token.";
  else if (login.error) error = sentence(login.error);

  return (
    <main className="relative flex min-h-svh items-center justify-center p-4">
      <title>Log in: Chunkfleet</title>
      <div className="absolute top-2 right-2">
        <ThemeMenu />
      </div>
      <Card className="w-full max-w-sm">
        <CardHeader>
          <CardTitle className="text-base" translate="no">
            Chunkfleet
          </CardTitle>
          <CardDescription>Log in with the admin token.</CardDescription>
        </CardHeader>
        <CardContent>
          <form id="login" noValidate onSubmit={submit}>
            <FieldGroup>
              <Field data-invalid={error !== "" || undefined}>
                <FieldLabel htmlFor="token">Admin token</FieldLabel>
                <Input
                  id="token"
                  name="token"
                  type="password"
                  autoComplete="current-password"
                  autoFocus={fine}
                  value={token}
                  aria-invalid={error !== "" || undefined}
                  onChange={(event) => {
                    setToken(event.target.value);
                    setMissing(false);
                    login.reset();
                  }}
                />
                <FieldError>{error}</FieldError>
                <FieldDescription>
                  The admin token was shown once, by the install script or at the panel's first start. <code>chunkfleet reset-admin-token</code> on the
                  panel's machine makes a new one.
                </FieldDescription>
              </Field>
            </FieldGroup>
          </form>
        </CardContent>
        <CardFooter>
          <Button type="submit" form="login" className="w-full" disabled={login.isPending}>
            {login.isPending && <Spinner data-icon="inline-start" />}
            {login.isPending ? "Logging in…" : "Log in"}
          </Button>
        </CardFooter>
      </Card>
    </main>
  );
}
