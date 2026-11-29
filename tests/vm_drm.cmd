send ls /dev/dri
expect duxdmtest@duxdmvm1
send sudo dmesg | grep -iE "drm|virtio-gpu|virtio_gpu" | tail -10
expect duxdmtest@duxdmvm1
send ls /lib/modules
expect duxdmtest@duxdmvm1
