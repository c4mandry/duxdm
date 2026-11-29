send sudo mkdir -p /usr/share/xsessions
expect duxdmtest@duxdmvm1
send echo W0Rlc2t0b3AgRW50cnldCk5hbWU9WDExIERlbW8gKHh0ZXJtKQpDb21tZW50PXh0ZXJtIGRlbW8gZm9yIGR1eGRtIHRlc3RpbmcKRXhlYz14dGVybSAtZmEgTW9ub3NwYWNlIC1mcyAxOCAtYmcgYmxhY2sgLWZnIHdoaXRlIC1nZW9tZXRyeSAxMDB4MzAKVHlwZT1BcHBsaWNhdGlvbgo= | base64 -d | sudo tee /usr/share/xsessions/duxdm-demo.desktop
expect duxdmtest@duxdmvm1
send cat /usr/share/xsessions/duxdm-demo.desktop
expect X11 Demo
