/* VK_LAYER_ARTO_fault: a Vulkan layer that makes vkAllocateMemory fail on
 * demand, to see what the engine does when the GPU gives out.
 *
 *   ARTO_VK_FAULT_MIN_BYTES=N     every allocation of N bytes or more fails
 *   ARTO_VK_FAULT_AFTER_BYTES=N   allocations fail once N bytes have succeeded
 *   ARTO_VK_FAULT_LOG=1           print every allocation and the running total
 *
 * A test tool: build it with build.sh and run the scenarios with run.sh.
 */
#include <vulkan/vulkan.h>
#include <vulkan/vk_layer.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define LAYER_NAME "VK_LAYER_ARTO_fault"

static PFN_vkGetInstanceProcAddr next_gipa;
static PFN_vkGetDeviceProcAddr next_gdpa;
static PFN_vkAllocateMemory next_allocate;
static VkInstance the_instance;
static unsigned long long total_bytes;
static unsigned long long min_bytes, after_bytes;
static int log_allocations, configured;

static void configure(void) {
    if (configured) return;
    configured = 1;
    const char *v;
    if ((v = getenv("ARTO_VK_FAULT_MIN_BYTES"))) min_bytes = strtoull(v, NULL, 10);
    if ((v = getenv("ARTO_VK_FAULT_AFTER_BYTES"))) after_bytes = strtoull(v, NULL, 10);
    log_allocations = getenv("ARTO_VK_FAULT_LOG") != NULL;
    fprintf(stderr, "[fault layer] min_bytes=%llu after_bytes=%llu\n", min_bytes, after_bytes);
}

static VKAPI_ATTR VkResult VKAPI_CALL fault_AllocateMemory(VkDevice device, const VkMemoryAllocateInfo *info,
                                                           const VkAllocationCallbacks *allocator, VkDeviceMemory *memory) {
    configure();
    unsigned long long size = info->allocationSize;
    int fail = (min_bytes && size >= min_bytes) || (after_bytes && total_bytes + size > after_bytes);
    if (log_allocations || fail)
        fprintf(stderr, "[fault layer] vkAllocateMemory %llu bytes (total so far %llu) -> %s\n", size, total_bytes,
                fail ? "VK_ERROR_OUT_OF_DEVICE_MEMORY" : "ok");
    if (fail) return VK_ERROR_OUT_OF_DEVICE_MEMORY;
    VkResult result = next_allocate(device, info, allocator, memory);
    if (result == VK_SUCCESS) total_bytes += size;
    return result;
}

static VKAPI_ATTR VkResult VKAPI_CALL fault_CreateInstance(const VkInstanceCreateInfo *info,
                                                           const VkAllocationCallbacks *allocator, VkInstance *instance) {
    VkLayerInstanceCreateInfo *chain = (VkLayerInstanceCreateInfo *)info->pNext;
    while (chain && !(chain->sType == VK_STRUCTURE_TYPE_LOADER_INSTANCE_CREATE_INFO && chain->function == VK_LAYER_LINK_INFO))
        chain = (VkLayerInstanceCreateInfo *)chain->pNext;
    if (!chain) return VK_ERROR_INITIALIZATION_FAILED;
    next_gipa = chain->u.pLayerInfo->pfnNextGetInstanceProcAddr;
    chain->u.pLayerInfo = chain->u.pLayerInfo->pNext;
    PFN_vkCreateInstance create = (PFN_vkCreateInstance)next_gipa(NULL, "vkCreateInstance");
    VkResult result = create(info, allocator, instance);
    if (result == VK_SUCCESS) the_instance = *instance;
    return result;
}

static VKAPI_ATTR VkResult VKAPI_CALL fault_CreateDevice(VkPhysicalDevice physical, const VkDeviceCreateInfo *info,
                                                         const VkAllocationCallbacks *allocator, VkDevice *device) {
    VkLayerDeviceCreateInfo *chain = (VkLayerDeviceCreateInfo *)info->pNext;
    while (chain && !(chain->sType == VK_STRUCTURE_TYPE_LOADER_DEVICE_CREATE_INFO && chain->function == VK_LAYER_LINK_INFO))
        chain = (VkLayerDeviceCreateInfo *)chain->pNext;
    if (!chain) return VK_ERROR_INITIALIZATION_FAILED;
    PFN_vkGetInstanceProcAddr gipa = chain->u.pLayerInfo->pfnNextGetInstanceProcAddr;
    next_gdpa = chain->u.pLayerInfo->pfnNextGetDeviceProcAddr;
    chain->u.pLayerInfo = chain->u.pLayerInfo->pNext;
    PFN_vkCreateDevice create = (PFN_vkCreateDevice)gipa(the_instance, "vkCreateDevice");
    VkResult result = create(physical, info, allocator, device);
    if (result == VK_SUCCESS) next_allocate = (PFN_vkAllocateMemory)next_gdpa(*device, "vkAllocateMemory");
    return result;
}

static VKAPI_ATTR VkResult VKAPI_CALL fault_EnumerateInstanceLayerProperties(uint32_t *count, VkLayerProperties *props) {
    if (props) {
        if (*count < 1) return VK_INCOMPLETE;
        memset(props, 0, sizeof *props);
        strcpy(props->layerName, LAYER_NAME);
        strcpy(props->description, "fails vkAllocateMemory on demand");
        props->specVersion = VK_API_VERSION_1_3;
        props->implementationVersion = 1;
    }
    *count = 1;
    return VK_SUCCESS;
}

static VKAPI_ATTR VkResult VKAPI_CALL fault_EnumerateInstanceExtensionProperties(const char *layer, uint32_t *count,
                                                                                 VkExtensionProperties *props) {
    if (layer && strcmp(layer, LAYER_NAME) == 0) { *count = 0; return VK_SUCCESS; }
    return VK_ERROR_LAYER_NOT_PRESENT;
}

static VKAPI_ATTR VkResult VKAPI_CALL fault_EnumerateDeviceExtensionProperties(VkPhysicalDevice physical, const char *layer,
                                                                               uint32_t *count, VkExtensionProperties *props) {
    if (layer && strcmp(layer, LAYER_NAME) == 0) { *count = 0; return VK_SUCCESS; }
    PFN_vkEnumerateDeviceExtensionProperties next =
        (PFN_vkEnumerateDeviceExtensionProperties)next_gipa(the_instance, "vkEnumerateDeviceExtensionProperties");
    return next(physical, layer, count, props);
}

VKAPI_ATTR PFN_vkVoidFunction VKAPI_CALL fault_GetDeviceProcAddr(VkDevice device, const char *name);

VKAPI_ATTR PFN_vkVoidFunction VKAPI_CALL fault_GetInstanceProcAddr(VkInstance instance, const char *name) {
    if (!strcmp(name, "vkGetInstanceProcAddr")) return (PFN_vkVoidFunction)fault_GetInstanceProcAddr;
    if (!strcmp(name, "vkCreateInstance")) return (PFN_vkVoidFunction)fault_CreateInstance;
    if (!strcmp(name, "vkCreateDevice")) return (PFN_vkVoidFunction)fault_CreateDevice;
    if (!strcmp(name, "vkGetDeviceProcAddr")) return (PFN_vkVoidFunction)fault_GetDeviceProcAddr;
    if (!strcmp(name, "vkAllocateMemory")) return (PFN_vkVoidFunction)fault_AllocateMemory;
    if (!strcmp(name, "vkEnumerateInstanceLayerProperties")) return (PFN_vkVoidFunction)fault_EnumerateInstanceLayerProperties;
    if (!strcmp(name, "vkEnumerateInstanceExtensionProperties")) return (PFN_vkVoidFunction)fault_EnumerateInstanceExtensionProperties;
    if (!strcmp(name, "vkEnumerateDeviceExtensionProperties")) return (PFN_vkVoidFunction)fault_EnumerateDeviceExtensionProperties;
    if (!next_gipa) return NULL;
    return next_gipa(instance, name);
}

VKAPI_ATTR PFN_vkVoidFunction VKAPI_CALL fault_GetDeviceProcAddr(VkDevice device, const char *name) {
    if (!strcmp(name, "vkGetDeviceProcAddr")) return (PFN_vkVoidFunction)fault_GetDeviceProcAddr;
    if (!strcmp(name, "vkAllocateMemory")) return (PFN_vkVoidFunction)fault_AllocateMemory;
    if (!next_gdpa) return NULL;
    return next_gdpa(device, name);
}
