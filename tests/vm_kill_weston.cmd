send sudo pkill -f "weston" 
expect duxdmtest@duxdmvm1
send ps aux | grep -E "Xorg|xterm|weston" | grep -v grep
expect duxdmtest@duxdmvm1
