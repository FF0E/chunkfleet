// Command chunkfleet-agent runs one machine's instances for the Chunkfleet panel:
// as systemd units with their own users, limits and sandboxing when it runs
// as root on a machine with systemd, and as its own child processes
// otherwise (architecture, section 7).
package main

import (
	"context"
	"flag"
	"fmt"
	"log/slog"
	"os"
	"os/signal"
	"syscall"

	"github.com/FF0E/chunkfleet/internal/agent"
)

// version is the release that make release names; a build of your own says dev.
var version = "dev"

func main() {
	config := flag.String("config", "chunkfleet-agent.toml", "the agent's settings file")
	showVersion := flag.Bool("version", false, "show the agent's version")
	flag.Parse()
	if *showVersion {
		fmt.Println("chunkfleet-agent", version)
		return
	}
	if version != "dev" {
		agent.Version = version
	}
	cfg, err := agent.LoadConfig(*config)
	if err != nil {
		fmt.Fprintln(os.Stderr, "chunkfleet-agent:", err)
		os.Exit(1)
	}
	log := slog.New(slog.NewTextHandler(os.Stderr, nil))
	ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
	go func() {
		<-ctx.Done()
		stop() // a second Ctrl+C ends the agent at once, without waiting for its servers
	}()
	if err := agent.Run(ctx, cfg, log); err != nil {
		fmt.Fprintln(os.Stderr, "chunkfleet-agent:", err)
		os.Exit(1)
	}
	log.Info("agent stopped")
}
