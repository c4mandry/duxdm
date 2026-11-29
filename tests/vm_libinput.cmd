send sudo pkill xterm
expect duxdmtest@duxdmvm1
send sudo apt-get install -y xserver-xorg-input-libinput
expect duxdmtest@duxdmvm1
send pgrep -a Xorg
expect duxdmtest@duxdmvm1
