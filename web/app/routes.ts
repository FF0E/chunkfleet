import { type RouteConfig, index, layout, route } from "@react-router/dev/routes";

export default [
  route("login", "routes/login.tsx"),
  layout("routes/layout.tsx", [
    index("routes/home.tsx"),
    route("instances", "routes/instances.tsx"),
    route("instances/:name/console", "routes/console.tsx"),
    route("components", "routes/components.tsx"),
    route("components/:name", "routes/component.tsx"),
    route("blueprints", "routes/blueprints.tsx"),
    route("machines", "routes/machines.tsx"),
    route("settings", "routes/settings.tsx"),
    route("*", "routes/not-found.tsx"),
  ]),
] satisfies RouteConfig;
