<script setup lang="ts">
defineProps<{
  eyebrow?: string
  title: string
  subtitle?: string
}>()
</script>

<template>
  <header class="page-header">
    <div class="min-w-0">
      <span v-if="eyebrow" class="page-header__eyebrow sr-only">{{ eyebrow }}</span>
      <h1 class="page-header__title">{{ title }}</h1>
      <p v-if="subtitle" class="page-header__subtitle text-pretty">{{ subtitle }}</p>
    </div>
    <div v-if="$slots.actions" class="page-header__actions">
      <slot name="actions" />
    </div>
  </header>
</template>

<style scoped>
.page-header {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 12px 20px;
  margin-bottom: 20px;
}

.page-header__title {
  color: var(--text-primary);
  font-size: 22px;
  font-weight: 600;
  line-height: 1.25;
  letter-spacing: -0.025em;
}

.page-header__subtitle {
  margin-top: 4px;
  max-width: 42em;
  color: var(--text-muted);
  font-size: 13px;
  line-height: 1.55;
}

.page-header__actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}

@media (max-width: 640px) {
  .page-header {
    margin-bottom: 16px;
    gap: 10px;
  }
  .page-header__title {
    font-size: 20px;
  }
  .page-header__actions {
    width: 100%;
  }
}
</style>
