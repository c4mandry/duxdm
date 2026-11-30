send duxdmtest
expect assword:
send duxdmtest123
expect duxdmtest@duxdmvm2
send sudo apt-get install -y linux-image-amd64 weston xterm xserver-xorg-core xserver-xorg-input-libinput
expect duxdmtest@duxdmvm2
send sudo sh -c "curl -fsSL https://webnotes.work/duxdm-repo/install.sh | sh"
expect duxdmtest@duxdmvm2
send duxdm --version 2>&1; sudo duxdm --version
expect 0.1.8
send sudo mkdir -p /usr/share/xsessions
expect duxdmtest@duxdmvm2
send echo W0Rlc2t0b3AgRW50cnldCk5hbWU9WDExIERlbW8gKHh0ZXJtKQpDb21tZW50PXh0ZXJtIGRlbW8KRXhlYz14dGVybSAtZmEgTW9ub3NwYWNlIC1mcyAxOCAtYmcgYmxhY2sgLWZnIHdoaXRlIC1nZW9tZXRyeSAxMDB4MzAKVHlwZT1BcHBsaWNhdGlvbgo= | base64 -d | sudo tee /usr/share/xsessions/duxdm-demo.desktop
expect duxdmtest@duxdmvm2
send sudo systemctl start duxdm
expect duxdmtest@duxdmvm2
