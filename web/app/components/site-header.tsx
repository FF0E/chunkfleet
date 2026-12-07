import { ListIcon, SignOutIcon } from "@phosphor-icons/react";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { cn } from "cn";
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

const pages = [
  { to: "/instances", label: "Instances" },
  { to: "/components", label: "Components" },
  { to: "/blueprints", label: "Blueprints" },
  { to: "/machines", label: "Machines" },
  { to: "/settings", label: "Settings" },
];

// SiteHeader holds the name, the pages, the theme and Log out. On a narrow
// screen the pages and Log out move into a menu.
export function SiteHeader() {
  const navigation = useNavigation();
  const queryClient = useQueryClient();
  const navigate = useNavigate();
  const logout = useMutation({
    mutationFn: () => request("DELETE", "/v1/session"),
    onSuccess: () => {
      queryClient.clear();
      navigate("/login", { replace: true });
    },
    onError: (error) => toast.add({ type: "error", title: "Could not log out", description: sentence(error) }),
  });
  return (
    <header className="sticky top-0 z-10 border-b bg-background">
      <div className="mx-auto flex h-12 max-w-7xl items-center gap-1 px-4 md:px-6">
        <Link to="/instances" translate="no" className="mr-4 font-heading text-sm font-semibold">
          Chunkfleet
        </Link>
        <nav aria-label="Pages" className="hidden items-center gap-1 md:flex">
          {pages.map((page) => (
            <NavLink
              key={page.to}
              to={page.to}
              className={({ isActive }) => cn(buttonVariants({ variant: "ghost", size: "sm" }), isActive && "bg-muted text-foreground")}
            >
              {page.label}
            </NavLink>
          ))}
        </nav>
        <div className="ml-auto flex items-center gap-1">
          {navigation.state !== "idle" && <Spinner className="text-muted-foreground" />}
          <ThemeMenu />
          <Button variant="ghost" size="sm" className="hidden md:inline-flex" disabled={logout.isPending} onClick={() => logout.mutate()}>
            <SignOutIcon data-icon="inline-start" />
            Log out
          </Button>
          <DropdownMenu>
            <DropdownMenuTrigger render={<Button variant="ghost" size="icon" className="md:hidden" aria-label="Pages" />}>
              <ListIcon />
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end" className="w-44">
              <DropdownMenuGroup>
                {pages.map((page) => (
                  <DropdownMenuItem key={page.to} className="aria-[current=page]:bg-muted" render={<NavLink to={page.to} />}>
                    {page.label}
                  </DropdownMenuItem>
                ))}
              </DropdownMenuGroup>
              <DropdownMenuSeparator />
              <DropdownMenuGroup>
                <DropdownMenuItem disabled={logout.isPending} onClick={() => logout.mutate()}>
                  <SignOutIcon />
                  Log out
                </DropdownMenuItem>
              </DropdownMenuGroup>
            </DropdownMenuContent>
          </DropdownMenu>
        </div>
      </div>
    </header>
  );
}
