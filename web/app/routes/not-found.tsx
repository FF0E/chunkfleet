import { Link } from "react-router";

import { Empty, EmptyDescription, EmptyHeader, EmptyTitle } from "~/components/ui/empty";

export default function NotFound() {
  return (
    <Empty>
      <title>No such page: Chunkfleet</title>
      <EmptyHeader>
        <EmptyTitle>There is no such page</EmptyTitle>
        <EmptyDescription>
          See the <Link to="/instances">instances</Link>, or pick a page above.
        </EmptyDescription>
      </EmptyHeader>
    </Empty>
  );
}
