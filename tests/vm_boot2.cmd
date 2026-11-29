expect login:
send duxdmtest
expect assword:
send duxdmtest123
expect duxdmtest@duxdmvm1
send ls /dev/dri
expect card0
send systemctl is-active duxdm
expect active
