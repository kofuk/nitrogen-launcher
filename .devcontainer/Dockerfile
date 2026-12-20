FROM mcr.microsoft.com/devcontainers/rust:1-bookworm

RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        dbus dbus-user-session foot fonts-dejavu-core \
        sway wayvnc novnc websockify \
    && rm -rf /var/lib/apt/lists/*

