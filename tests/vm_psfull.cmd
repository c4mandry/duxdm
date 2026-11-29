send pgrep -a Xorg; pgrep -a xterm; ls /tmp/duxdm-* 2>&1
expect duxdmtest@duxdmvm1
send ps -ef | head -60
expect duxdmtest@duxdmvm1
