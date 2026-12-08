// Command chunkfleet is the Chunkfleet panel: it keeps the desired state of every
// machine and instance, and answers the admin and the agents over HTTP. It also
// packs blueprint folders into the zips the panel imports.
package main

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"io"
	"log/slog"
	"net/http"
	"os"
	"os/signal"
	"path/filepath"
	"strings"
	"syscall"
	"time"

	"github.com/FF0E/chunkfleet/internal/blueprint"
	"github.com/FF0E/chunkfleet/internal/panel"
)

// version is the release that make release names; a build of your own says dev.
var version = "dev"

const usage = `Usage:
  chunkfleet serve [-config chunkfleet.toml]              run the panel
  chunkfleet reset-admin-token [-config chunkfleet.toml]  replace the admin token and show the new one
  chunkfleet add-machine [-config chunkfleet.toml] <name> add a machine and show its agent's token line
  chunkfleet version                                      show the panel's version
  chunkfleet pack [-o folder] [-push] [-panel address] <blueprint folder>...
      make <name>-<version>.zip from each blueprint folder; with -push, also send
      it to the panel, with the admin token in the CHUNKFLEET_TOKEN environment variable
`

func main() {
	if len(os.Args) < 2 {
		fmt.Fprint(os.Stderr, usage)
		os.Exit(2)
	}
	var err error
	switch os.Args[1] {
	case "serve":
		err = serve(os.Args[2:])
	case "reset-admin-token":
		err = resetAdminToken(os.Args[2:])
	case "add-machine":
		err = addMachine(os.Args[2:])
	case "version":
		fmt.Println("chunkfleet", version)
	case "pack":
		err = pack(os.Args[2:])
	default:
		fmt.Fprint(os.Stderr, usage)
		os.Exit(2)
	}
	if err != nil {
		fmt.Fprintln(os.Stderr, "chunkfleet:", err)
		os.Exit(1)
	}
}

func configFlag(name string) (*flag.FlagSet, *string) {
	flags := flag.NewFlagSet(name, flag.ExitOnError)
	return flags, flags.String("config", "chunkfleet.toml", "the panel's bootstrap file")
}

func serve(args []string) error {
	flags, config := configFlag("serve")
	flags.Parse(args)
	cfg, err := panel.LoadConfig(*config, true)
	if err != nil {
		return err
	}
	db, err := panel.OpenDB(cfg.Database)
	if err != nil {
		return err
	}
	defer db.Close()
	token, err := panel.EnsureAdminToken(db)
	if err != nil {
		return err
	}
	if token != "" {
		fmt.Printf("Admin token, shown only this once: %s\nKeep it safe. \"chunkfleet reset-admin-token\" replaces it.\n", token)
	}

	log := slog.New(slog.NewTextHandler(os.Stderr, nil))
	srv := panel.New(db, cfg.Files, log)
	hs := &http.Server{Addr: cfg.Listen, Handler: srv, ReadHeaderTimeout: 10 * time.Second, IdleTimeout: 2 * time.Minute}
	ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
	defer stop()
	failed := make(chan error, 1)
	go func() { failed <- hs.ListenAndServe() }()
	log.Info("panel listening", "address", cfg.Listen, "database", cfg.Database, "files", cfg.Files)
	select {
	case err := <-failed:
		return err
	case <-ctx.Done():
	}
	log.Info("panel stopping")
	srv.Stop()
	shutdown, cancel := context.WithTimeout(context.Background(), 10*time.Second)
	defer cancel()
	if err := hs.Shutdown(shutdown); err != nil && !errors.Is(err, http.ErrServerClosed) {
		return err
	}
	return nil
}

func resetAdminToken(args []string) error {
	flags, config := configFlag("reset-admin-token")
	flags.Parse(args)
	// No defaults here: a mistyped path must not quietly make a new panel.
	cfg, err := panel.LoadConfig(*config, false)
	if err != nil {
		return err
	}
	db, err := panel.OpenDB(cfg.Database)
	if err != nil {
		return err
	}
	defer db.Close()
	token, err := panel.ResetAdminToken(db)
	if err != nil {
		return err
	}
	fmt.Printf("New admin token, shown only this once: %s\nAny earlier token no longer works.\n", token)
	return nil
}

func addMachine(args []string) error {
	flags, config := configFlag("add-machine")
	flags.Parse(args)
	if flags.NArg() != 1 {
		fmt.Fprint(os.Stderr, usage)
		os.Exit(2)
	}
	cfg, err := panel.LoadConfig(*config, false)
	if err != nil {
		return err
	}
	db, err := panel.OpenDB(cfg.Database)
	if err != nil {
		return err
	}
	defer db.Close()
	name := flags.Arg(0)
	token, err := panel.AddMachine(db, name)
	if err != nil {
		return err
	}
	fmt.Printf("Added the machine %s. The line for its agent's settings file, shown only this once:\ntoken = %q\n", name, token)
	return nil
}

func pack(args []string) error {
	flags := flag.NewFlagSet("pack", flag.ExitOnError)
	out := flags.String("o", ".", "the folder the zips go into")
	push := flags.Bool("push", false, "also send each zip to the panel")
	address := flags.String("panel", "http://127.0.0.1:8080", "the panel's address, for -push")
	// Flags may also follow the folders, as in "chunkfleet pack blueprints/smp -push".
	var dirs []string
	for {
		flags.Parse(args)
		if flags.NArg() == 0 {
			break
		}
		dirs = append(dirs, flags.Arg(0))
		args = flags.Args()[1:]
	}
	if len(dirs) == 0 {
		return errors.New("pack needs a blueprint folder, such as blueprints/smp")
	}
	// The token comes from the environment, because other users of the
	// machine can see a program's arguments.
	token := os.Getenv("CHUNKFLEET_TOKEN")
	if *push && token == "" {
		return errors.New("-push needs the admin token in the CHUNKFLEET_TOKEN environment variable")
	}
	for _, dir := range dirs {
		zip, err := packZip(dir, *out)
		if err != nil {
			return fmt.Errorf("%s: %w", dir, err)
		}
		fmt.Println("made", zip)
		if *push {
			if err := pushZip(zip, strings.TrimRight(*address, "/"), token); err != nil {
				return fmt.Errorf("%s: %w", zip, err)
			}
		}
	}
	return nil
}

// packZip packs one component folder into <name>-<version>.zip in the folder
// out, and returns the zip's path.
func packZip(dir, out string) (string, error) {
	if err := os.MkdirAll(out, 0o755); err != nil {
		return "", err
	}
	// Written under a temporary name first, so a failed pack leaves no zip
	// that looks finished.
	tmp, err := os.CreateTemp(out, ".pack-*")
	if err != nil {
		return "", err
	}
	defer os.Remove(tmp.Name()) // fails harmlessly once the file has its name
	bp, err := blueprint.Pack(dir, tmp)
	if cerr := tmp.Close(); err == nil {
		err = cerr
	}
	if err != nil {
		return "", err
	}
	// A temporary file is readable only by its owner, but a zip holds no secrets.
	if err := os.Chmod(tmp.Name(), 0o644); err != nil {
		return "", err
	}
	path := filepath.Join(out, bp.Name+"-"+bp.Version+".zip")
	return path, os.Rename(tmp.Name(), path)
}

// pushZip sends a blueprint zip to the panel's import.
func pushZip(path, address, token string) error {
	data, err := os.ReadFile(path)
	if err != nil {
		return err
	}
	req, err := http.NewRequest(http.MethodPost, address+"/v1/blueprints", bytes.NewReader(data))
	if err != nil {
		return err
	}
	req.Header.Set("Authorization", "Bearer "+token)
	req.Header.Set("Content-Type", "application/zip")
	resp, err := http.DefaultClient.Do(req)
	if err != nil {
		return err
	}
	defer resp.Body.Close()
	switch resp.StatusCode {
	case http.StatusCreated:
		fmt.Println("imported", path)
		return nil
	case http.StatusOK:
		fmt.Println("the panel already has", path)
		return nil
	}
	var e struct {
		Error string `json:"error"`
	}
	json.NewDecoder(io.LimitReader(resp.Body, 4096)).Decode(&e)
	return fmt.Errorf("the panel answered %s: %s", resp.Status, e.Error)
}
