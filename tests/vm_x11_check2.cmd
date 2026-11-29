send ps aux | grep -E "Xorg|xterm" | grep -v grep
expect duxdmtest@duxdmvm1
send cat /etc/systemd/system/duxdm.service.d/env.conf
expect duxdmtest@duxdmvm1
send systemctl show duxdm -p Environment
expect duxdmtest@duxdmvm1
