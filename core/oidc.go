package main

import (
	"context"
	"encoding/json"
	"errors"
	"github.com/coreos/go-oidc/v3/oidc"
	"golang.org/x/oauth2"
	"net/http"
	"net/url"
	"os"
	"slices"
	"strings"
	"time"
)

var oidcFields = map[string]string{
	"name": "Name", "client_id": "ClientId", "client_secret": "ClientSecret", "authorization_url": "AuthUrl", "token_url": "TokenUrl", "user_info_url": "UserInfoUrl",
	"redirect_url": "RedirectUrl", "logout_url": "LogoutUrl", "user_identifier_field": "UserIdentifierField", "scopes": "Scopes", "auth_style": "AuthStyle",
	"auto_create_user": "AutoCreateUser", "password_login_disabled": "PasswordLoginDisabled", "require_email_verified": "RequireEmailVerified",
}
var oidcVariables = map[string]string{
	"name": "PROVIDER_NAME", "client_id": "CLIENT_ID", "client_secret": "CLIENT_SECRET", "authorization_url": "AUTH_URL", "token_url": "TOKEN_URL", "user_info_url": "USERINFO_URL",
	"redirect_url": "REDIRECT_URL", "logout_url": "LOGOUT_URL", "user_identifier_field": "USER_IDENTIFIER", "scopes": "SCOPES", "auth_style": "AUTH_STYLE",
}
var oidcFlags = map[string]string{"enabled": "ENABLED", "auto_create_user": "AUTO_CREATE_USER", "password_login_disabled": "DISABLE_PASSWORD_LOGIN", "require_email_verified": "REQUIRE_EMAIL_VERIFIED"}
var oidcDefaults = row{"id": 1, "name": "", "client_id": "", "client_secret": "", "authorization_url": "", "token_url": "", "user_info_url": "", "redirect_url": "", "logout_url": "", "user_identifier_field": "sub", "scopes": "openid email profile", "auth_style": "auto", "auto_create_user": 0, "password_login_disabled": 0, "require_email_verified": 1}

func (a *application) loadProvider(ctx context.Context) error {
	m := row{}
	for k, name := range oidcFlags {
		if raw := env("OIDC_"+name, ""); raw != "" {
			if !slices.Contains([]string{"1", "true", "on", "yes", "0", "false", "off", "no"}, strings.ToLower(raw)) {
				return errors.New("invalid OIDC_" + name)
			}
			m[k] = integer(truth(raw))
		}
	}
	if issuer := env("OIDC_ISSUER", ""); issuer != "" {
		u, e := url.Parse(issuer)
		if e != nil || !webURL(issuer) || u.RawQuery != "" || u.Fragment != "" {
			return errors.New("invalid OIDC issuer")
		}
		var d destinations
		if e = a.db.with(ctx, 1, false, func(u *unit) { d = u.outbound() }); e != nil {
			return e
		}
		if !trustedOIDC(issuer, d) {
			return errors.New("insecure or disallowed OIDC issuer")
		}
		provider, e := oidc.NewProvider(oidc.ClientContext(ctx, d.client(12*time.Second)), issuer)
		if e != nil {
			return errors.New("OIDC discovery failed")
		}
		a.issuer = provider
		m["issuer"] = issuer
		m["authorization_url"] = provider.Endpoint().AuthURL
		m["token_url"] = provider.Endpoint().TokenURL
		m["user_info_url"] = provider.UserInfoEndpoint()
		var fields struct {
			End string `json:"end_session_endpoint"`
		}
		if provider.Claims(&fields) == nil && fields.End != "" {
			m["logout_url"] = fields.End
		}
	}
	for k, name := range oidcVariables {
		if v, ok := os.LookupEnv("OIDC_" + name); ok {
			m[k] = strings.TrimSpace(v)
		}
	}
	if name := env("OIDC_CLIENT_SECRET_FILE", ""); name != "" {
		f, e := os.Open(name)
		if e != nil {
			return errors.New("cannot open OIDC_CLIENT_SECRET_FILE")
		}
		b, e := readLimit(f, 64<<10)
		f.Close()
		if e != nil || trimmed(string(b)) == "" {
			return errors.New("invalid OIDC_CLIENT_SECRET_FILE")
		}
		m["client_secret"] = trimmed(string(b))
	}
	a.oidcManaged = m
	return nil
}
func (a *application) provider(u *unit) row {
	return merge(oidcDefaults, u.one("SELECT * FROM oauth_settings ORDER BY id LIMIT 1"), row{"enabled": u.val("SELECT oidc_oauth_enabled FROM admin LIMIT 1")}, a.oidcManaged)
}
func trustedOIDC(raw string, d destinations) bool {
	if !d.permits(raw) {
		return false
	}
	loc, e := url.Parse(raw)
	if e != nil || loc.Fragment != "" {
		return false
	}
	if loc.Scheme == "https" {
		return true
	}
	return d.allowed[strings.ToLower(loc.Host)]
}
func providerReady(c row, d destinations) bool {
	if trimmed(c["client_id"]) == "" || !webURL(str(c["redirect_url"])) || !anomalyLabel.MatchString(str(c["user_identifier_field"])) {
		return false
	}
	for _, k := range []string{"authorization_url", "token_url", "user_info_url"} {
		if !trustedOIDC(str(c[k]), d) {
			return false
		}
	}
	return trimmed(c["logout_url"]) == "" || trustedOIDC(str(c["logout_url"]), d)
}
func (p *page) identityProvider() (row, destinations) {
	var cfg row
	var d destinations
	fail(p.app.db.with(p.ctx, 1, false, func(u *unit) { cfg = p.app.provider(u); d = u.outbound() }))
	return cfg, d
}
func (p *page) configureProvider(action string) {
	p.write(func(u *unit) {
		current := p.app.provider(u)
		d := u.outbound()
		if action == "enableoidc" {
			if _, managed := p.app.oidcManaged["enabled"]; managed {
				fail(fault(403, "managed", "Managed by deployment."))
			}
			on := truth(p.rowIn["oidcEnabled"])
			if on && !providerReady(current, d) {
				fail(invalid("Configure the identity provider first."))
			}
			u.exec("UPDATE admin SET oidc_oauth_enabled=?,login_disabled=0", integer(on))
			return
		}
		existing := u.one("SELECT * FROM oauth_settings ORDER BY id LIMIT 1")
		data := merge(oidcDefaults, existing)
		for column, suffix := range oidcFields {
			if _, managed := p.app.oidcManaged[column]; managed {
				continue
			}
			raw, ok := p.rowIn["oidc"+suffix]
			if !ok {
				continue
			}
			if _, flag := oidcFlags[column]; flag {
				data[column] = integer(truth(raw))
				continue
			}
			if column == "client_secret" && (trimmed(raw) == "" || trimmed(raw) == "********") {
				continue
			}
			if !simpleValue(raw, 4096) {
				fail(invalid("Invalid configuration."))
			}
			data[column] = trimmed(raw)
		}
		effective := merge(data, p.app.oidcManaged)
		if !providerReady(effective, d) {
			fail(invalid("Invalid or incomplete identity provider settings."))
		}
		if trimmed(current["client_secret"]) != "" && current["client_secret"] == effective["client_secret"] && (current["token_url"] != effective["token_url"] || current["client_id"] != effective["client_id"]) {
			fail(invalid("Re-enter the client secret for the new destination."))
		}
		if p.rowIn["oidcEnabled"] != nil {
			if _, managed := p.app.oidcManaged["enabled"]; !managed {
				u.exec("UPDATE admin SET oidc_oauth_enabled=?,login_disabled=0", integer(truth(p.rowIn["oidcEnabled"])))
			}
		}
		if existing == nil {
			u.insert("oauth_settings", data)
		} else {
			u.edit("oauth_settings", omit(data, "id", "updated_at", "created_at"), "id=?", existing["id"])
		}
	})
	p.success(row{"message": p.t("success")})
}
func oauthConfig(c row) *oauth2.Config {
	auth := oauth2.AuthStyleAutoDetect
	switch c["auth_style"] {
	case "in_params", "params", "client_secret_post", "post":
		auth = oauth2.AuthStyleInParams
	case "in_header", "header", "client_secret_basic", "basic":
		auth = oauth2.AuthStyleInHeader
	}
	return &oauth2.Config{ClientID: str(c["client_id"]), ClientSecret: str(c["client_secret"]), Endpoint: oauth2.Endpoint{AuthURL: str(c["authorization_url"]), TokenURL: str(c["token_url"]), AuthStyle: auth}, RedirectURL: str(c["redirect_url"]), Scopes: strings.Fields(str(c["scopes"]))}
}
func (p *page) startOIDC(c row) string {
	state, browser, nonce := randomHex(24), randomHex(24), randomHex(24)
	verifier := oauth2.GenerateVerifier()
	fail(p.app.db.with(p.ctx, 0, true, func(u *unit) {
		u.challenge("oidc", state+":"+browser, row{"nonce": nonce, "pkce": verifier, "config": hashText(compact(c))}, 600)
	}))
	p.setCookie("wallos_oidc", browser, 600, true)
	return oauthConfig(c).AuthCodeURL(state, oauth2.S256ChallengeOption(verifier), oidc.Nonce(nonce))
}
func (p *page) providerClaims(c row, d destinations, pending row, code string) row {
	client := d.client(15 * time.Second)
	ctx := oidc.ClientContext(p.ctx, client)
	cfg := oauthConfig(c)
	token, e := cfg.Exchange(ctx, code, oauth2.VerifierOption(str(pending["pkce"])))
	fail(e)
	if !token.Valid() || !strings.EqualFold(token.Type(), "bearer") {
		fail(denied)
	}
	var idToken *oidc.IDToken
	if provider := p.app.issuer; provider != nil {
		raw, _ := token.Extra("id_token").(string)
		idToken, e = provider.VerifierContext(ctx, &oidc.Config{ClientID: cfg.ClientID}).Verify(ctx, raw)
		fail(e)
		if !same(idToken.Nonce, str(pending["nonce"])) || idToken.Subject == "" {
			fail(denied)
		}
		if idToken.AccessTokenHash != "" {
			fail(idToken.VerifyAccessToken(token.AccessToken))
		}
	}
	// Endpoint-only OAuth2 configurations use the configured userinfo endpoint
	// over an authenticated channel. Never interpret unsigned ID token claims.
	req, e := http.NewRequestWithContext(ctx, "GET", str(c["user_info_url"]), nil)
	fail(e)
	token.SetAuthHeader(req)
	req.Header.Set("Accept", "application/json")
	resp, e := client.Do(req)
	fail(e)
	defer resp.Body.Close()
	if resp.StatusCode != 200 {
		fail(denied)
	}
	raw, e := readLimit(resp.Body, 256<<10)
	fail(e)
	var claims row
	decoder := json.NewDecoder(strings.NewReader(string(raw)))
	decoder.UseNumber()
	fail(decoder.Decode(&claims))
	if idToken != nil && claims["sub"] != idToken.Subject {
		fail(denied)
	}
	return claims
}
func (p *page) linkIdentity(c, claims row) row {
	key := str(c["user_identifier_field"])
	if _, ok := claims[key].(string); !ok {
		if _, ok := claims[key].(json.Number); !ok {
			fail(denied)
		}
	}
	sub := trimmed(claims[key])
	if sub == "" || !simpleValue(sub, 512) {
		fail(denied)
	}
	email := trimmed(claims["email"])
	verified := truth(claims["email_verified"])
	provider := hashText(filled(c["issuer"], str(c["user_info_url"])) + "\n" + key)
	var account row
	var hash string
	if truth(c["auto_create_user"]) {
		exists, e := first(p.ctx, p.app.db.read, "SELECT count(*) AS n FROM user WHERE oidc_sub=? OR email=? COLLATE NOCASE", sub, email)
		fail(e)
		if integer(exists["n"]) == 0 {
			hash = passwordHash(randomHex(30))
		}
	}
	fail(p.app.db.with(p.ctx, 1, true, func(u *unit) {
		if hashText(compact(c)) != hashText(compact(p.app.provider(u))) {
			fail(denied)
		}
		existing := u.rows("SELECT * FROM user WHERE oidc_sub=? LIMIT 2", sub)
		if len(existing) > 1 {
			fail(denied)
		}
		if len(existing) == 1 {
			account = existing[0]
		} else {
			if !validEmail(email) || truth(c["require_email_verified"]) && !verified {
				fail(denied)
			}
			users := u.rows("SELECT * FROM user WHERE email=? COLLATE NOCASE LIMIT 2", email)
			if len(users) > 1 {
				fail(denied)
			}
			if len(users) == 1 {
				account = users[0]
				if trimmed(account["oidc_sub"]) != "" || !verified && integer(account["id"]) == 1 {
					fail(denied)
				}
				u.exec("UPDATE user SET oidc_sub=? WHERE id=?", sub, account["id"])
				account = u.one("SELECT * FROM user WHERE id=?", account["id"])
			} else {
				if hash == "" || u.val("SELECT 1 FROM user WHERE id=1") == nil {
					fail(denied)
				}
				name := trimmed(claims["preferred_username"])
				if name == "" || len(name) > 80 || badUsername.MatchString(name) {
					name = "user-" + randomHex(8)
				}
				if u.val("SELECT 1 FROM user WHERE username=? COLLATE NOCASE", name) != nil {
					name += "-" + randomHex(6)
				}
				account = u.createAccount(row{"oidc_sub": sub, "email": email, "username": name, "language": p.lang, "firstname": claims["given_name"], "lastname": claims["family_name"]}, hash, "oidc")
			}
		}
		uid := account["id"]
		if account["account_status"] != "active" {
			fail(denied)
		}
		u.exec("INSERT OR IGNORE INTO federated_accounts(user_id,source) VALUES(?,?)", uid, provider)
		if u.val("SELECT source FROM federated_accounts WHERE user_id=?", uid) != provider {
			fail(denied)
		}
		if verified && strings.EqualFold(email, str(account["email"])) {
			u.exec("DELETE FROM email_verification WHERE user_id=?", uid)
		}
		if u.val("SELECT 1 FROM email_verification WHERE user_id=?", uid) != nil {
			fail(denied)
		}
	}))
	return account
}
func (p *page) markIdentity() {
	p.write(func(u *unit) {
		u.challenge("oidc-confirmed", p.session, row{"uid": p.uid}, 600)
		u.challenge("oidc-session", p.session, row{"uid": p.uid}, sessionAge)
	})
}
func (p *page) oidc() {
	p.w.Header().Set("Referrer-Policy", "no-referrer")
	err := capture(func() {
		if !p.get() {
			fail(denied)
		}
		c, d := p.identityProvider()
		if !truth(c["enabled"]) || !providerReady(c, d) {
			fail(denied)
		}
		if p.path == "includes/oidc/oidc_login" || p.path == "oidc/login" {
			p.redirect(p.startOIDC(c))
			return
		}
		q := p.r.URL.Query()
		code, state, browser := q.Get("code"), q.Get("state"), p.cookie("wallos_oidc")
		callback, e := url.Parse(str(c["redirect_url"]))
		fail(e)
		if callback.RequestURI() == "" || callback.EscapedPath() != p.r.URL.EscapedPath() && !(callback.Path == "" && p.r.URL.Path == "/") || len(state) != 48 || len(browser) != 48 || code == "" || len(code) > 4096 {
			fail(denied)
		}
		p.setCookie("wallos_oidc", "", -1, true)
		var pending row
		fail(p.app.db.with(p.ctx, 0, true, func(u *unit) { pending = u.challengeData("oidc", state+":"+browser, true) }))
		if pending == nil || !same(str(pending["config"]), hashText(compact(c))) {
			fail(denied)
		}
		claims := p.providerClaims(c, d, pending, code)
		account := p.linkIdentity(c, claims)
		if truth(account["totp_enabled"]) {
			token := randomHex(32)
			fail(p.app.db.with(p.ctx, 0, true, func(u *unit) {
				u.challenge("login", token, row{"id": account["id"], "version": account["session_version"], "oidc": true}, 300)
			}))
			p.setCookie("wallos_challenge", token, 300, true)
			p.redirect("/totp.php")
			return
		}
		p.signIn(account, false)
		p.markIdentity()
		p.redirect("/index.php")
	})
	if err != nil {
		p.redirect("/login.php?error=oidc_login_failed")
	}
}
