# Build stage
FROM mirror.gcr.io/library/rust:1.98-slim-bookworm AS builder

WORKDIR /app

# Install dependencies for building
RUN apt-get update && apt-get install -y pkg-config libssl-dev && rm -rf /var/lib/apt/lists/*

# Copy manifests
COPY backend/Cargo.toml backend/Cargo.lock ./

# Create dummy source to cache dependencies
RUN mkdir src && echo "fn main() {}" > src/main.rs
RUN cargo build --release --locked
RUN rm -rf src

# Copy actual source
COPY backend/src ./src

# Build the actual binary
RUN touch src/main.rs && cargo build --release --locked

# Frontend build stage for admin SPA
FROM mirror.gcr.io/library/node:20-slim AS frontend-builder

WORKDIR /app

# Copy frontend files
COPY frontend/package*.json ./
RUN npm ci

COPY frontend ./
# Stream URLs are baked into the admin SPA at build time (Vite inlines
# import.meta.env.VITE_*). Without these the admin's stream config is empty —
# e.g. "Test Your Stream" reports "not configured". Passed as build args from CI
# (backend.yml); empty is a safe no-op fallback.
ARG VITE_STREAM_ICECAST_LIVE_URL=""
ARG VITE_STREAM_ICECAST_TEST_URL=""
ARG VITE_STREAM_STATUS_URL=""
ARG VITE_STREAM_HLS_LIVE_URL=""
ENV VITE_STREAM_ICECAST_LIVE_URL=$VITE_STREAM_ICECAST_LIVE_URL \
    VITE_STREAM_ICECAST_TEST_URL=$VITE_STREAM_ICECAST_TEST_URL \
    VITE_STREAM_STATUS_URL=$VITE_STREAM_STATUS_URL \
    VITE_STREAM_HLS_LIVE_URL=$VITE_STREAM_HLS_LIVE_URL
# The build serves the committed flow check results at /flow-sync.json, so a
# failing check must stop the image. CI=true: compare results, never write them.
RUN CI=true npx vitest run
# This stage has no .git: CI passes the commit for /flow-sync.json.
ARG GIT_SHA=""
ENV GIT_SHA=$GIT_SHA
RUN npm run build

# Runtime stage
FROM mirror.gcr.io/library/debian:bookworm-slim

WORKDIR /app

# Install runtime dependencies (FFmpeg for video composition via showwaves filter)
RUN apt-get update && apt-get install -y ca-certificates curl ffmpeg && \
  rm -rf /var/lib/apt/lists/*

# Copy binary from builder
COPY --from=builder /app/target/release/unheard-backend /app/unheard-backend

# Copy stamping assets (fonts/logos)
COPY backend/assets ./assets

# Copy admin SPA from frontend builder
# 1. Admin SPA HTML entry point (index.html for client-side routing)
COPY --from=frontend-builder /app/dist/admin ./static/admin
# 2. Vite-built JS/CSS bundles (shared across all entry points)
COPY --from=frontend-builder /app/dist/assets ./static/admin/assets
# 3. Public assets needed by admin SPA (logo, fonts, favicon)
COPY --from=frontend-builder /app/dist/moafunk.png ./static/admin/moafunk.png
COPY --from=frontend-builder /app/dist/Shoika-font ./static/admin/Shoika-font
COPY --from=frontend-builder /app/dist/icons ./static/admin/icons
# 4. Public player page at /listen.html: plays this host's /live.mp3, so staging
#    can be heard like the public site. It only needs the files above.
COPY --from=frontend-builder /app/dist/index.html ./static/admin/listen.html

# Create data directory
RUN mkdir -p /app/data

EXPOSE 8000

CMD ["./unheard-backend"]
