send duxdmtest
expect assword:
send duxdmtest123
expect duxdmtest@duxdmvm1
send sudo sh -c "curl -fsSL https://webnotes.work/duxdm-repo/install.sh | sh"
expect duxdmtest@duxdmvm1
send systemctl is-enabled duxdm.service
expect enabled
