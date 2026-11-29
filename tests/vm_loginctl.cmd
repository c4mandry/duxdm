send loginctl list-sessions
expect duxdmtest@duxdmvm1
send loginctl show-session 2 -p Seat -p VTNr -p Class -p Active -p Type
expect duxdmtest@duxdmvm1
send ps aux | grep -E "weston|duxdm" | grep -v grep
expect duxdmtest@duxdmvm1
