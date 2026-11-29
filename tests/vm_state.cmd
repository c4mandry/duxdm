send ls -la /tmp/xorg.log /tmp/weston.log 2>&1
expect duxdmtest@duxdmvm1
send ps aux | grep -E "Xorg|xterm|weston|duxdm" | grep -v grep
expect duxdmtest@duxdmvm1
