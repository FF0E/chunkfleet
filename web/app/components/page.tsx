import { cn } from "cn";

// The top of every page: its title and what the page is for.

export function PageHeader({ className, ...props }: React.ComponentProps<"div">) {
  return <div className={cn("flex flex-col gap-1", className)} {...props} />;
}

export function PageTitle({ className, ...props }: React.ComponentProps<"h1">) {
  return <h1 className={cn("font-heading text-xl font-semibold text-balance", className)} {...props} />;
}

export function PageDescription({ className, ...props }: React.ComponentProps<"p">) {
  return (
    <p
      className={cn("max-w-prose text-xs/relaxed text-muted-foreground [&_a]:underline [&_a]:underline-offset-4", className)}
      {...props}
    />
  );
}
