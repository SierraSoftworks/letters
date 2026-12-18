# Server

`letters-server` shares folders of `.let` files with the people an OpenID Connect provider names. It
is one static program with one settings file, and it owns no content: its folders are plain files that
open without it.

## What it needs

- **An identity provider.** Any OpenID Connect provider that names a person, and their groups.
- **Folders.** One for each space it shares, and a state directory on a local disk.
- **An address.** `https://` and a host. A reverse proxy or `tailscale serve` supplies the certificate.

## Getting it

Each [release](https://github.com/SierraSoftworks/letters/releases/latest) publishes the server twice.

- **Binary.** `letters-server-x86_64-unknown-linux-musl`, a static Linux program.
- **Image.** `ghcr.io/sierrasoftworks/letters-server`, tagged `X.Y.Z`, `X.Y` and `X`.
- **Settings.** Read from `/etc/letters/server.toml`, or the file `--config` or `LETTERS_CONFIG` names.

```sh
docker run -d --name letters \
  -p 127.0.0.1:8080:8080 \
  -v /etc/letters:/etc/letters:ro \
  -v /var/lib/letters:/var/lib/letters \
  -v /srv/letters:/srv/letters \
  ghcr.io/sierrasoftworks/letters-server:0.1
```

In a container, set `server.listen` to `0.0.0.0:8080`.

## Minimal settings

```toml
[server]
url = "https://letters.example.com"
state = "/var/lib/letters"

[auth.oidc]
issuer = "https://idp.example.com"
client_id = "letters"
client_secret_file = "/etc/letters/oidc-secret"

[[space]]
name = "Home"
path = "/srv/letters/home/{username}"

[[space]]
name = "Family"
path = "/srv/letters/family"
editors = ["family"]
```

- **Redirect address.** Register `https://letters.example.com/auth/callback` with the provider.
- **Check.** `letters-server --check` reads the settings and says what is wrong with them.
- **Health.** `GET /health` answers `200 ok` with no sign-in.

## Where next

- [Letters on a tailnet](./tailscale.md) sets a server up with Tailscale as the provider.
- [Operating a server](./operating.md) covers every setting, backups, upgrades and the log.
