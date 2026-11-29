send tail -30 /tmp/xorg.log
expect duxdmtest@duxdmvm1
send ls -la /var/log/Xorg.0.log 2>&1
expect duxdmtest@duxdmvm1
