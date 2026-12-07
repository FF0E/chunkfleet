package panel

import (
	"crypto/sha256"
	"database/sql"
	"encoding/hex"
	"uuid"
)

const adminTokenSetting = "admin-token-hash"

// newToken makes a token: a random UUID, whose 122 random bits are too many to
// guess, so no lockout is needed.
func newToken() string {
	return uuid.NewV4().String()
}

// tokenHash is all the database keeps of a token, so a copy of the database
// grants nothing. Parsing first lets a token pasted in capitals still match.
func tokenHash(token string) (string, bool) {
	u, err := uuid.Parse(token)
	if err != nil {
		return "", false
	}
	sum := sha256.Sum256([]byte(u.String()))
	return hex.EncodeToString(sum[:]), true
}

// EnsureAdminToken makes the admin token at the panel's first start. It
// returns the token only when it made one, so the token is shown just once.
func EnsureAdminToken(db *sql.DB) (string, error) {
	var n int
	if err := db.QueryRow(`SELECT COUNT(*) FROM settings WHERE name = ?`, adminTokenSetting).Scan(&n); err != nil {
		return "", err
	}
	if n > 0 {
		return "", nil
	}
	return ResetAdminToken(db)
}

// ResetAdminToken replaces the admin token and returns the new one. A running
// panel reads the hash on every request, so the old token stops working at once.
func ResetAdminToken(db *sql.DB) (string, error) {
	token := newToken()
	hash, _ := tokenHash(token)
	_, err := db.Exec(`REPLACE INTO settings (name, value) VALUES (?, ?)`, adminTokenSetting, hash)
	return token, err
}
