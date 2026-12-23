<script setup lang="ts">
import { computed } from 'vue'
import { locale, t } from './i18n'

const props = defineProps<{timestamp?: number | string}>()
const label = computed(() => {
  const date = new Date(props.timestamp ?? NaN)
  if (!Number.isFinite(date.getTime())) return t('Earlier messages above')
  const formatter = new Intl.DateTimeFormat(locale.value, {
    month: 'short',
    day: 'numeric',
    year: date.getFullYear() === new Date().getFullYear() ? undefined : 'numeric',
  })
  return t('Earlier messages above · {date}', { date: formatter.format(date) })
})
</script>

<template>
  <span class="history-divider" aria-live="off"><span>{{ label }}</span></span>
</template>

<style scoped>
.history-divider { display: flex; gap: 9px; align-items: center; font-size: .92em; color: var(--muted); margin: 7px 0; }
.history-divider > span { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.history-divider::before, .history-divider::after { content: ""; flex: 1; height: 1px; background: var(--border); }
</style>
