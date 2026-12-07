// Package web is the panel's web app, a React single page app (README.md),
// which the panel's program carries once it is built, so the pages need
// nothing from the internet.
package web

import "embed"

// Files holds the built app in build/client, which npm run build makes and
// git leaves out, and build-missing.html, which the panel serves in its place
// until then. One pattern takes both, since a pattern that matches no file
// stops the Go build, as in a fresh clone.
//
//go:embed all:build*
var Files embed.FS
