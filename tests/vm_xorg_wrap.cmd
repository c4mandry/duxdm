send echo IyEvYmluL3NoCmV4ZWMgPi90bXAveG9yZy5sb2cgMj4mMQpleGVjIC91c3IvYmluL1hvcmcgIiRAIgo= | base64 -d | sudo tee /usr/local/bin/xorg-wrap
expect duxdmtest@duxdmvm1
send sudo chmod +x /usr/local/bin/xorg-wrap
expect duxdmtest@duxdmvm1
send sudo mkdir -p /etc/systemd/system/duxdm.service.d
expect duxdmtest@duxdmvm1
send echo W1NlcnZpY2VdCkVudmlyb25tZW50PURVWERNX1hTRVJWRVI9L3Vzci9sb2NhbC9iaW4veG9yZy13cmFwCg== | base64 -d | sudo tee /etc/systemd/system/duxdm.service.d/env.conf
expect duxdmtest@duxdmvm1
send sudo systemctl daemon-reload
expect duxdmtest@duxdmvm1
send sudo systemctl restart duxdm
expect duxdmtest@duxdmvm1
