package panel

import (
	"context"
	"database/sql"
	"embed"
	"fmt"
	"io/fs"
	"os"
	"path"
	"strconv"
	"strings"

	_ "modernc.org/sqlite" // pure Go, so the programs build without cgo
)

//go:embed migrations/*.sql
var migrations embed.FS

// OpenDB opens the database the bootstrap file names and brings its tables up
// to date.
func OpenDB(conn string) (*sql.DB, error) {
	driver, file, _ := strings.Cut(conn, ":")
	if driver != "sqlite" {
		return nil, fmt.Errorf("database %q: only sqlite is supported yet", conn)
	}
	// The database holds secret settings, so only the panel's user may
	// read it. SQLite gives its journal files the mode of the database file.
	f, err := os.OpenFile(file, os.O_RDWR|os.O_CREATE, 0o600)
	if err != nil {
		return nil, err
	}
	f.Close()
	// Immediate transactions take the write lock when they begin, so a write
	// from another process, such as reset-admin-token beside a running panel,
	// makes them wait within the busy timeout instead of failing halfway.
	db, err := sql.Open("sqlite", file+"?_busy_timeout=5000&_foreign_keys=1&_journal_mode=WAL&_txlock=immediate")
	if err != nil {
		return nil, err
	}
	// SQLite writes one transaction at a time anyway and every query here is
	// short, so one connection costs nothing and rules out lock errors inside
	// the panel. A held watch does not keep it.
	db.SetMaxOpenConns(1)
	if err := migrate(db); err != nil {
		db.Close()
		return nil, err
	}
	return db, nil
}

// migrate runs the embedded migrations the database has not had yet, in the
// order of their numbers. Migration files are only ever added, never edited.
func migrate(db *sql.DB) error {
	if _, err := db.Exec(`CREATE TABLE IF NOT EXISTS migrations (version INTEGER NOT NULL PRIMARY KEY)`); err != nil {
		return err
	}
	names, err := fs.Glob(migrations, "migrations/*.sql")
	if err != nil {
		return err
	}
	for _, name := range names {
		number, _, _ := strings.Cut(path.Base(name), "_")
		version, err := strconv.Atoi(number)
		if err != nil {
			return fmt.Errorf("migration %s: the name must start with its number", name)
		}
		var done int
		if err := db.QueryRow(`SELECT COUNT(*) FROM migrations WHERE version = ?`, version).Scan(&done); err != nil {
			return err
		}
		if done > 0 {
			continue
		}
		body, err := migrations.ReadFile(name)
		if err != nil {
			return err
		}
		if err := runMigration(db, version, string(body)); err != nil {
			return fmt.Errorf("migration %s: %w", name, err)
		}
	}
	return nil
}

func runMigration(db *sql.DB, version int, body string) error {
	tx, err := db.Begin()
	if err != nil {
		return err
	}
	defer tx.Rollback()
	// One statement per call, because the MariaDB driver runs only one.
	// Comment lines go first, so only a statement may not contain a semicolon.
	var lines []string
	for _, line := range strings.Split(body, "\n") {
		if !strings.HasPrefix(strings.TrimSpace(line), "--") {
			lines = append(lines, line)
		}
	}
	for _, stmt := range strings.Split(strings.Join(lines, "\n"), ";") {
		if strings.TrimSpace(stmt) == "" {
			continue
		}
		if _, err := tx.Exec(stmt); err != nil {
			return err
		}
	}
	if _, err := tx.Exec(`INSERT INTO migrations (version) VALUES (?)`, version); err != nil {
		return err
	}
	return tx.Commit()
}

// querier is a database or a transaction.
type querier interface {
	QueryContext(ctx context.Context, query string, args ...any) (*sql.Rows, error)
	QueryRowContext(ctx context.Context, query string, args ...any) *sql.Row
}

// rowsOf runs a query and returns its rows, each read by scan.
func rowsOf[T any](ctx context.Context, q querier, scan func(*sql.Rows, *T) error, query string, args ...any) ([]T, error) {
	rows, err := q.QueryContext(ctx, query, args...)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	list := []T{}
	for rows.Next() {
		var v T
		if err := scan(rows, &v); err != nil {
			return nil, err
		}
		list = append(list, v)
	}
	return list, rows.Err()
}

func scanOne[T any](rows *sql.Rows, v *T) error { return rows.Scan(v) }

func count(ctx context.Context, q querier, query string, args ...any) (int, error) {
	var n int
	err := q.QueryRowContext(ctx, query, args...).Scan(&n)
	return n, err
}
