send sudo apt-get update
expect duxdmtest@duxdmvm1
send sudo apt-get install -y --allow-downgrades duxdm
expect duxdmtest@duxdmvm1
send duxdm --version 2>&1; dpkg -s duxdm | grep Version
expect 0.1.6
send sudo systemctl restart duxdm
expect duxdmtest@duxdmvm1
