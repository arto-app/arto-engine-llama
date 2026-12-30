#!/bin/sh
# Build the fault layer next to its manifest (needs the Vulkan headers:
# libvulkan-dev on Debian) and show that the loader takes it.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
cc -shared -fPIC -O2 -Wall -o "$here/libVkLayer_arto_fault.so" "$here/fault.c"
VK_LAYER_PATH=$here VK_LOADER_LAYERS_ENABLE=VK_LAYER_ARTO_fault vulkaninfo --summary 2>/dev/null \
  | grep -E 'VK_LAYER_ARTO_fault|deviceName'
