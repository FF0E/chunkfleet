import { ListIcon, SignOutIcon } from "@phosphor-icons/react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link, NavLink, useNavigate, useNavigation } from "react-router";

import { ThemeMenu } from "~/components/theme-menu";
import { Button, buttonVariants } from "~/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "~/components/ui/dropdown-menu";
import { Spinner } from "~/components/ui/spinner";
import { toast } from "~/components/ui/toast";
import { request, sentence } from "~/lib/api";
import { sessionQuery } from "~/lib/queries";
import { cn } from "~/lib/utils";

const pages = [
  { to: "/instances", label: "Instances" },
  { to: "/modules", label: "Modules" },
  { to: "/nodes", label: "Nodes" },
  { to: "/settings", label: "Settings" },
];

// SiteHeader holds the network's name, the pages, the theme and Sign out. On a narrow screen the pages
// and Sign out move into a menu.
export function SiteHeader() {
  const navigation = useNavigation();
  const queryClient = useQueryClient();
  const navigate = useNavigate();
  const session = useQuery(sessionQuery);
  const signOut = useMutation({
    mutationFn: () => request("DELETE", "/api/session"),
    onSuccess: () => {
      queryClient.clear();
      void navigate("/login", { replace: true });
    },
    onError: (error) => toast.add({ type: "error", title: "Could not sign out", description: sentence(error) }),
  });
  return (
    <header className="sticky top-0 z-10 border-b bg-background">
      <div className="mx-auto flex h-12 max-w-7xl items-center gap-1 px-4 md:px-6">
        <Link to="/instances" translate="no" className="mr-4 font-heading text-sm font-semibold capitalize">
          {session.data?.name ?? "Panel"}
        </Link>
        <nav aria-label="Pages" className="hidden items-center gap-1 md:flex">
          {pages.map((page) => (
            <NavLink
              key={page.to}
              to={page.to}
              className={({ isActive }) =>
                cn(buttonVariants({ variant: "ghost", size: "sm" }), isActive && "bg-muted text-foreground")
              }
            >
              {page.label}
            </NavLink>
          ))}
        </nav>
        <div className="ml-auto flex items-center gap-1">
          {navigation.state !== "idle" && <Spinner className="text-muted-foreground" />}
          <ThemeMenu />
          <Button
            variant="ghost"
            size="sm"
            className="hidden md:inline-flex"
            disabled={signOut.isPending}
            onClick={() => signOut.mutate()}
          >
            <SignOutIcon data-icon="inline-start" />
            Sign out
          </Button>
          <DropdownMenu>
            <DropdownMenuTrigger
              render={<Button variant="ghost" size="icon" className="md:hidden" aria-label="Pages" />}
            >
              <ListIcon />
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end" className="w-44">
              <DropdownMenuGroup>
                {pages.map((page) => (
                  <DropdownMenuItem
                    key={page.to}
                    className="aria-[current=page]:bg-muted"
                    render={<NavLink to={page.to} />}
                  >
                    {page.label}
                  </DropdownMenuItem>
                ))}
              </DropdownMenuGroup>
              <DropdownMenuSeparator />
              <DropdownMenuGroup>
                <DropdownMenuItem disabled={signOut.isPending} onClick={() => signOut.mutate()}>
                  <SignOutIcon />
                  Sign out
                </DropdownMenuItem>
              </DropdownMenuGroup>
            </DropdownMenuContent>
          </DropdownMenu>
        </div>
      </div>
    </header>
  );
}
