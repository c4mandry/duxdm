send sudo systemctl start duxdm
expect duxdmtest@duxdmvm1
send systemctl is-active duxdm
expect active
send loginctl list-sessions
expect duxdmtest@duxdmvm1
