send pgrep -a Xorg; pgrep -a xterm
expect duxdmtest@duxdmvm1
send loginctl show-session c3 -p Seat -p VTNr -p Class -p Active -p Type 2>/dev/null || loginctl list-sessions
expect duxdmtest@duxdmvm1
send grep -E "Using system|modeset|drm" /tmp/xorg.log | head -5
expect duxdmtest@duxdmvm1
