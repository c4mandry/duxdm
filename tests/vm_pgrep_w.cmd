send pgrep -a weston
expect duxdmtest@duxdmvm1
send pgrep -a xterm
expect duxdmtest@duxdmvm1
send ls -la /run/user/1000/ | grep wayland
expect duxdmtest@duxdmvm1
