raw \x0d
sleep 1
expect login:
send duxdmtest
expect assword:
send duxdmtest123
expect duxdmtest@duxdmvm1
send sudo duxdm --version
expect 0.1.7
send systemctl is-active duxdm
expect active
