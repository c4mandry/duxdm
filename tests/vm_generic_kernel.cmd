send sudo apt-get install -y linux-image-amd64
expect duxdmtest@duxdmvm1
send ls /boot/vmlinuz-6.12.118+deb13-amd64 /boot/initrd.img-6.12.118+deb13-amd64
expect vmlinuz
