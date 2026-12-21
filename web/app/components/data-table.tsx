import { cn } from "~/lib/utils";

import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "~/components/ui/table";

// A table that turns into one card per row where it is narrower than 48rem,
// as on a phone. The header row then goes, each cell with a label shows it
// before its content, and empty cells go.

export function DataTable({ className, ...props }: React.ComponentProps<typeof Table>) {
  return (
    <div className="@container">
      <Table className={cn("@max-3xl:block", className)} {...props} />
    </div>
  );
}

export function DataTableHeader({ className, ...props }: React.ComponentProps<typeof TableHeader>) {
  return <TableHeader className={cn("@max-3xl:hidden", className)} {...props} />;
}

export function DataTableHead({ className, ...props }: React.ComponentProps<typeof TableHead>) {
  return <TableHead className={cn("text-muted-foreground", className)} {...props} />;
}

export function DataTableBody({ className, ...props }: React.ComponentProps<typeof TableBody>) {
  return <TableBody className={cn("@max-3xl:flex @max-3xl:flex-col @max-3xl:gap-3", className)} {...props} />;
}

export function DataTableRow({ className, ...props }: React.ComponentProps<typeof TableRow>) {
  return (
    <TableRow
      className={cn(
        "align-top @max-3xl:flex @max-3xl:flex-col @max-3xl:border-b-0 @max-3xl:p-2 @max-3xl:ring-1 @max-3xl:ring-foreground/10",
        className,
      )}
      {...props}
    />
  );
}

export function DataTableCell({
  label,
  className,
  children,
  ...props
}: React.ComponentProps<typeof TableCell> & { label?: string }) {
  return (
    <TableCell
      data-label={label}
      className={cn(
        "align-top whitespace-normal @max-3xl:px-0 @max-3xl:py-1 @max-3xl:[&:has(>div:empty)]:hidden",
        label &&
          "@max-3xl:grid @max-3xl:grid-cols-[7rem_minmax(0,1fr)] @max-3xl:gap-3 @max-3xl:before:text-muted-foreground @max-3xl:before:content-[attr(data-label)]",
        className,
      )}
      {...props}
    >
      <div className="min-w-0">{children}</div>
    </TableCell>
  );
}
