send ps -o pid,ppid,lstart,cmd -p 891
expect duxdmtest@duxdmvm1
send ps -ef | grep -E "891|du[0-9]" | grep -v grep
expect duxdmtest@duxdmvm1
