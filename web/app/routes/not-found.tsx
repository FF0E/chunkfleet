import { Link } from "react-router";

import { Button } from "~/components/ui/button";
import { Empty, EmptyContent, EmptyDescription, EmptyHeader, EmptyTitle } from "~/components/ui/empty";

export default function NotFound() {
  return (
    <Empty>
      <title>Not found</title>
      <EmptyHeader>
        <EmptyTitle>There is no such page</EmptyTitle>
        <EmptyDescription>The address may be mistyped, or the page has moved.</EmptyDescription>
      </EmptyHeader>
      <EmptyContent>
        <Button render={<Link to="/instances" />}>Go to the instances</Button>
      </EmptyContent>
    </Empty>
  );
}
