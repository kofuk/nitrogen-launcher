FROM mcr.microsoft.com/devcontainers/rust:trixie

RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        cmake libasound2-dev libpulse-dev libpipewire-0.3-dev libfontconfig-dev dbus dbus-user-session foot fonts-dejavu-core fonts-noto-cjk \
        grim jq libgl1-mesa-dri libegl1 libudev-dev libwayland-dev \
        libxkbcommon-dev novnc sway wayvnc websockify xwayland \
    && rm -rf /var/lib/apt/lists/*
