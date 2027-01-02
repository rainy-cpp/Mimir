<script setup lang="ts">
withDefaults(defineProps<{ size?: number }>(), { size: 28 })
</script>

<template>
  <svg
    :width="size"
    :height="size"
    viewBox="0 0 32 32"
    fill="none"
    aria-hidden="true"
    class="brand-mark"
  >
    <rect
      x="1"
      y="1"
      width="30"
      height="30"
      rx="8.5"
      fill="#141416"
      stroke="#2a2a30"
      stroke-width="1"
    />
    <path
      d="M8.2 22V10.2L16 17.6L23.8 10.2V22"
      stroke="#ffffff"
      stroke-width="2.6"
      stroke-linecap="round"
      stroke-linejoin="round"
    />
    <circle cx="16" cy="23" r="1.75" fill="#4f75ff" />
  </svg>
</template>

<style scoped>
.brand-mark {
  flex: none;
}
</style>
