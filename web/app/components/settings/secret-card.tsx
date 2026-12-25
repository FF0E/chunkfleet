import { useMutation } from "@tanstack/react-query";

import { Confirm } from "~/components/confirm";
import { Button } from "~/components/ui/button";
import { Card, CardContent, CardDescription, CardFooter, CardHeader, CardTitle } from "~/components/ui/card";
import { toast } from "~/components/ui/toast";
import { request, sentence } from "~/lib/api";
import { invalidateAll } from "~/lib/queries";

// SecretCard replaces Velocity's modern forwarding secret, which signs every player's identity
// between Velocity and the servers. It is never shown.
export function SecretCard({ set }: { set: boolean }) {
  const renew = useMutation({
    mutationFn: () => request("PATCH", "/api/settings", { forwarding_secret: "generate" }),
    onSuccess: () => {
      void invalidateAll();
      toast.add({
        type: "success",
        title: "Made a new forwarding secret",
        description: "Restart Velocity and every server to use it.",
      });
    },
    onError: (error) =>
      toast.add({ type: "error", title: "Could not make a new secret", description: sentence(error) }),
  });
  return (
    <Card>
      <CardHeader>
        <CardTitle>Forwarding secret</CardTitle>
        <CardDescription>
          Velocity signs each player's identity with this secret, and every server refuses a login that is not signed
          with it. So nobody can pass Velocity by and log in at a server's port under another player's name.
        </CardDescription>
      </CardHeader>
      <CardContent className="text-sm">
        {set
          ? "A secret is set. It was made when the core was installed, and it is never shown."
          : "No secret is set: every server will refuse every login."}
      </CardContent>
      <CardFooter>
        <Confirm
          title="Make a new forwarding secret?"
          description="Servers take it at their next start. Until Velocity and a server both have the new one, that server refuses logins: restart Velocity and every server."
          action="Make a new secret"
          onConfirm={() => renew.mutate()}
        >
          <Button variant="outline" disabled={renew.isPending}>
            Make a new secret
          </Button>
        </Confirm>
      </CardFooter>
    </Card>
  );
}
