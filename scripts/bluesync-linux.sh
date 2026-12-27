#!/bin/sh
# BlueSync on Linux.   build:  ./bluesync-linux.sh build    (needs Rust and libasound2-dev)
#                      listen: ./bluesync-linux.sh listen   (asks for the room code)
#                      send:   ./bluesync-linux.sh send     (this computer's sound to all)
# send works with PulseAudio and PipeWire (pactl, parec: package pulseaudio-utils).
set -eu
cd "$(dirname "$0")/.."
bin=target/release/receiver

case "${1:-}" in
build)
    cargo build --release -p receiver
    ;;
listen)
    shift
    exec "$bin" "$@"
    ;;
send)
    code=$(shuf -i 0-999999 -n 1)
    speakers=$(pactl get-default-sink)
    # All sound goes into a silent output first, and from there in sync to every device.
    module=$(pactl load-module module-null-sink sink_name=bluesync)
    own=
    cleanup() {
        pactl set-default-sink "$speakers"
        pactl unload-module "$module"
        [ -z "$own" ] || kill "$own" 2>/dev/null || true
    }
    trap cleanup EXIT
    trap 'exit 1' INT TERM
    pactl set-default-sink bluesync
    # This computer's own speakers are one more receiver.
    (sleep 2; PULSE_SINK=$speakers exec "$bin" --host 127.0.0.1 --code "$code" --name "This computer") \
        </dev/zero >/dev/null 2>&1 &
    own=$!
    echo "Ctrl+C stops it and puts the sound back."
    parec -d bluesync.monitor --format=s16le --rate=48000 --channels=2 --latency-msec=20 |
        "$bin" --send --code "$code"
    ;;
*)
    sed -n '2,5p' "$0"
    exit 1
    ;;
esac
