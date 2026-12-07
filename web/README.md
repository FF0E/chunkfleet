# The web app

The panel's pages are a React single page app, which the panel's program carries once it is built, so running it needs nothing but the panel. The app uses only the panel's [admin API](../docs/api.md). Building it needs Node.js, as the [requirements](../docs/development.md#requirements) say.

| Path | What it holds |
|---|---|
| `app/root.tsx` | The document, the theme script, the providers, and the page while the app starts |
| `app/routes.ts` | Each page and its address |
| `app/routes/` | One module per page, with its `clientLoader`; `layout.tsx` holds the header and the notices around every page but the login |
| `app/components/` | Our components, by page, made of the shadcn components in `app/components/ui/`, which the shadcn CLI writes |
| `app/lib/` | The API client and its types, the queries, the theme, the form checks and the formats |
| `web.go`, `build-missing.html` | The Go package that embeds the built app, and the page the panel serves while it has none |

## Build and check

```
npm ci
npm run build
npm run typecheck
npm run lint
```

The build goes into `build/client`, which git leaves out, and the panel's Go build then carries it; `make` in the repository's root does both. Run the type check and ESLint, with the React Hooks and TanStack Query plugins, after each change. `npm run dev` serves the app with hot reload at http://localhost:5173 and passes `/v1/` on to a panel at 127.0.0.1:8080, so logging in works as usual.

## Conventions

- **Stack.** React Router in framework mode with SPA mode (`ssr: false`), Vite, strict TypeScript at the newest version that typescript-eslint supports (6.0), TanStack Query, and shadcn/ui on Tailwind CSS with the Lyra style on Base UI, neutral colors, Phosphor icons and the Oxanium font from npm. Nothing loads from the internet.
- **Components.** Add shadcn components with `npx shadcn@latest add`, never by hand, and build pages from them: `Field` for forms, `Alert` for callouts, `Empty` for empty states, `toast` for feedback, and `AlertDialog` to ask before a stop, a restart, a removal or a move. `app/components/data-table.tsx` turns a table into cards on a phone.
- **Reading data.** Every request goes through TanStack Query. Each page's `clientLoader` waits for its data from `queryClient.query()` through `load()`, which sends the app to the login page on a 401, and components read the same queries with `useSuspenseQuery`. Never use `ensureQueryData` or `staleTime: 'static'`, which return cached data even after an invalidation. The client's default `staleTime` is 5 s.
- **Writes.** Every write, forms included, is a `useMutation` that invalidates the queries it changes, never a `clientAction` or `useFetcher`. Forms check their input before they send it, and each write reports its result in a toast or at its field.
- **Polling.** With `refetchInterval`: the notices and the instances every 2 s, and a console every second.
- **Login.** The panel keeps the admin token in a cookie that the app cannot read ([login](../docs/api.md#login)), and the app never stores it.
- **Theme.** The system's light or dark setting, also when it changes, unless the admin picks Light or Dark, which `localStorage` remembers. The script in `app/lib/theme.ts` applies it before the first paint.
- **States.** Every page shows its loading, empty and error states, and works on a phone.
- **Text.** Sentence case and plain language. The name Chunkfleet is the only branding.
