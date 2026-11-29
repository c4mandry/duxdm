send duxdmtest
expect assword:
send duxdmtest123
expect duxdmtest@duxdmvm1
send dpkg -s duxdm | grep Version
expect duxdmtest@duxdmvm1
send ps aux | grep -E "apt|dpkg" | grep -v grep
expect duxdmtest@duxdmvm1
