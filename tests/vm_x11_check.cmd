send ps aux | grep -E "Xorg|xterm" | grep -v grep
expect duxdmtest@duxdmvm1
send ls -la /tmp/.X11-unix/
expect duxdmtest@duxdmvm1
