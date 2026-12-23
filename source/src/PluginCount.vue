<script setup lang="ts">
import type { Component } from 'vue'

defineProps<{ icon: Component; text: string; strong: boolean }>()
</script>

<template>
  <span class="tile-plugin-count" :class="{strong}">
    <component :is="icon" :size="14" aria-hidden="true"/>
    <span>{{ text }}</span>
  </span>
</template>
