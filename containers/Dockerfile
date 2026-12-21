# syntax=docker/dockerfile:1

FROM docker.io/rust:1.98.0-slim AS builder
ARG destination=/srv/app
WORKDIR ${destination}
RUN \
  apt-get update && \
  apt-get --assume-yes --no-install-recommends install \
    ca-certificates \
    gcc \
    libc-dev && \
  rm -rf /var/lib/apt/lists/* && \
  rustup target add wasm32-unknown-unknown
RUN --mount=type=cache,target=/usr/local/cargo/registry \
  cargo install trunk --locked
COPY [".", "${destination}"]
RUN --mount=type=cache,target=${destination}/target \
  cd crates/sages && \
  trunk build --release --public-url "/"

FROM docker.io/alpine:3.24
ARG app_dir=/srv/app
ARG port=8080
ARG user=sages
RUN \
  apk add lighttpd && \
  adduser -D -H "${user}" "${user}" && \
  { \
    printf 'index-file.names = ( "index.html" )\n' && \
    printf 'mimetype.assign = (\n' && \
    printf '  ".html"   => "text/html",\n' && \
    printf '  ".htm"    => "text/html",\n' && \
    printf '  ".css"    => "text/css",\n' && \
    printf '  ".csv"    => "text/csv",\n' && \
    printf '  ".xml"    => "application/xml",\n' && \
    printf '  ".js"     => "application/javascript",\n' && \
    printf '  ".json"   => "application/json",\n' && \
    printf '  ".rss"    => "application/rss+xml",\n' && \
    printf '  ".atom"   => "application/atom+xml",\n' && \
    printf '  ".xhtml"  => "application/xhtml+xml",\n' && \
    printf '  ".ttf"    => "font/ttf",\n' && \
    printf '  ".eot"    => "application/vnd.ms-fontobject",\n' && \
    printf '  ".otf"    => "font/otf",\n' && \
    printf '  ".woff"   => "font/woff",\n' && \
    printf '  ".woff2"  => "font/woff2",\n' && \
    printf '  ".wasm"   => "application/wasm",\n' && \
    printf '  ".svg"    => "image/svg+xml",\n' && \
    printf '  ".txt"    => "text/plain",\n' && \
    printf '  ".md"     => "text/markdown",\n' && \
    printf '  ".map"    => "application/json",\n' && \
    printf '  ""        => "application/octet-stream"\n' && \
    printf ')\n' && \
    printf 'server.document-root = "/srv/app"\n' && \
    printf 'server.feature-flags += (\n' && \
    printf '  "server.h2c" => "disable",\n' && \
    printf '  "server.h2proto" => "disable"\n' && \
    printf ')\n' && \
    printf 'server.groupname = "%s"\n' "${user}" && \
    printf 'server.port = %d\n' "${port}" && \
    printf 'server.username = "%s"\n' "${user}" && \
    printf 'static-file.exclude-extensions ' && \
    printf '= ( ".fcgi", ".php", ".rb", "~", ".inc" )\n'; \
  } >/etc/lighttpd/lighttpd.conf
COPY \
  --chown=${user}:${user} \
  --from=builder \
  ["/srv/app/crates/sages/dist", "${app_dir}"]
EXPOSE ${port}
USER ${user}
WORKDIR ${app_dir}
