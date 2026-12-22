import { type RouteConfig, index, layout, route } from "@react-router/dev/routes";

export default [
  route("login", "routes/login.tsx"),
  layout("routes/layout.tsx", [
    index("routes/home.tsx"),
    route("instances", "routes/instances.tsx"),
    route("instances/:id", "routes/instance.tsx"),
    route("modules", "routes/modules.tsx"),
    route("modules/:name", "routes/module.tsx"),
    route("nodes", "routes/nodes.tsx"),
    route("settings", "routes/settings.tsx"),
    route("*", "routes/not-found.tsx"),
  ]),
] satisfies RouteConfig;
