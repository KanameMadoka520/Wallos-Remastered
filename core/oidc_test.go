package main

import (
	"crypto/rand"
	"crypto/rsa"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"net/url"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/go-jose/go-jose/v4"
	"github.com/go-jose/go-jose/v4/jwt"
	"golang.org/x/oauth2"
)

func TestFederatedLogin(t *testing.T) {
	db := freshDB(t)
	seedAccounts(t, db)
	app := &application{db: db, root: t.TempDir()}
	ctx := t.Context()
	secret := randomHex(20)
	secretFile := filepath.Join(t.TempDir(), "oidc")
	if e := os.WriteFile(secretFile, []byte(secret+"\n"), 0600); e != nil {
		t.Fatal(e)
	}
	key, e := rsa.GenerateKey(rand.Reader, 2048)
	if e != nil {
		t.Fatal(e)
	}
	signer, e := jose.NewSigner(jose.SigningKey{Algorithm: jose.RS256, Key: key}, (&jose.SignerOptions{}).WithHeader("kid", "fixture"))
	if e != nil {
		t.Fatal(e)
	}
	var states sync.Map
	provider := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		host := "http://" + r.Host
		w.Header().Set("Content-Type", "application/json")
		send := func(v any) {
			if e := json.NewEncoder(w).Encode(v); e != nil {
				t.Error(e)
			}
		}
		switch r.URL.Path {
		case "/.well-known/openid-configuration":
			send(row{"issuer": host, "authorization_endpoint": host + "/authorize", "token_endpoint": host + "/token", "userinfo_endpoint": host + "/userinfo", "jwks_uri": host + "/keys", "id_token_signing_alg_values_supported": []string{"RS256"}})
		case "/keys":
			send(jose.JSONWebKeySet{Keys: []jose.JSONWebKey{{Key: &key.PublicKey, KeyID: "fixture", Algorithm: "RS256", Use: "sig"}}})
		case "/token":
			user, pw, _ := r.BasicAuth()
			code := r.FormValue("code")
			pending, ok := states.LoadAndDelete(code)
			if user != "wallos" || pw != secret || !ok || pending.(url.Values).Get("code_challenge") != oauth2.S256ChallengeFromVerifier(r.FormValue("code_verifier")) {
				w.WriteHeader(401)
				return
			}
			nonce := pending.(url.Values).Get("nonce")
			if code == "nonce" {
				nonce = "different"
			}
			raw, e := jwt.Signed(signer).Claims(row{"iss": host, "sub": "alice", "aud": "wallos", "iat": time.Now().Unix(), "exp": time.Now().Unix() + 120, "nonce": nonce}).Serialize()
			if e != nil {
				t.Error(e)
			}
			send(row{"id_token": raw, "access_token": code, "token_type": "Bearer", "expires_in": 120})
		case "/userinfo":
			subject := "alice"
			if r.Header.Get("Authorization") == "Bearer other" {
				subject = "other"
			}
			send(row{"sub": subject, "email": "other@example.invalid", "email_verified": r.Header.Get("Authorization") != "Bearer unverified"})
		default:
			w.WriteHeader(404)
		}
	}))
	defer provider.Close()
	idp, _ := url.Parse(provider.URL)
	if _, e := db.write.Exec("UPDATE admin SET local_webhook_notifications_allowlist=?", idp.Host); e != nil {
		t.Fatal(e)
	}
	for key, value := range map[string]string{"ENABLED": "1", "ISSUER": provider.URL, "CLIENT_SECRET_FILE": secretFile, "CLIENT_SECRET": "not-used", "CLIENT_ID": "wallos", "REDIRECT_URL": "https://app.example/index.php", "DISABLE_PASSWORD_LOGIN": "true", "REQUIRE_EMAIL_VERIFIED": "true", "AUTH_STYLE": "basic"} {
		t.Setenv("OIDC_"+key, value)
	}
	if e := app.loadProvider(ctx); e != nil {
		t.Fatal(e)
	}
	get := func(link string, cookie *http.Cookie) *http.Response {
		r := httptest.NewRequest("GET", "https://app.example"+link, nil)
		if cookie != nil {
			r.AddCookie(cookie)
		}
		rec := httptest.NewRecorder()
		app.ServeHTTP(rec, r)
		return rec.Result()
	}
	for _, code := range []string{"nonce", "other", "unverified", "good"} {
		init := get("/includes/oidc/oidc_login.php", nil)
		auth, e := init.Location()
		if e != nil || auth.Host != idp.Host {
			t.Fatalf("OIDC start %d, %v, %v", init.StatusCode, auth, e)
		}
		if auth.Query().Get("code_challenge_method") != "S256" {
			t.Fatal("missing PKCE")
		}
		states.Store(code, auth.Query())
		callback := "/index.php?code=" + code + "&state=" + auth.Query().Get("state")
		cookie := init.Cookies()[0]
		if get(callback, nil).Header.Get("Location") == "/index.php" {
			t.Fatal("unbound flow")
		}
		resp := get(callback, cookie)
		location := resp.Header.Get("Location")
		if (code == "good") != (location == "/index.php") {
			t.Fatalf("case %s returned %d %q", code, resp.StatusCode, location)
		}
		if !strings.HasPrefix(get(callback, cookie).Header.Get("Location"), "/login.php") {
			t.Fatal("replayed callback")
		}
	}
	if e := db.with(ctx, 2, false, func(u *unit) {
		if u.val("SELECT oidc_sub FROM user WHERE id=2") != "alice" || u.val("SELECT 1 FROM web_sessions WHERE user_id=2") == nil {
			t.Fatal("account link missing")
		}
		if u.val("SELECT 1 FROM request_logs WHERE instr(path,'?')>0") != nil {
			t.Fatal("callback query logged")
		}
	}); e != nil {
		t.Fatal(e)
	}
}
