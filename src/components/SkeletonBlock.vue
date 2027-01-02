<script setup lang="ts">
withDefaults(
  defineProps<{
    width?: string
    height?: string
    radius?: string
  }>(),
  { width: '100%', height: '16px', radius: '12px' },
)
</script>

<template>
  <div class="skeleton" :style="{ width, height, borderRadius: radius }" aria-hidden="true"></div>
</template>
