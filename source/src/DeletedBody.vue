<script setup lang="ts">
import { t } from './i18n'

defineProps<{ text: string }>()
</script>

<template>
  <del :title="t('This message has been deleted')">{{ text }}</del><span class="visually-hidden">{{ t('This message has been deleted') }}</span>
</template>

<style scoped>
del { color: var(--deleted-text); text-decoration: line-through 0.1em; text-decoration-skip-ink: none; }
</style>
