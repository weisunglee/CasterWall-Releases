<script setup lang="ts">
import { ref, watch } from 'vue'
import { Coins } from 'pulsoicon-vue/icons/coins'
import { t } from './i18n'

export interface Reward { title:string; cost:number }
const props = defineProps<{ reward:Reward; icon?:string; author?:string }>()
const failed = ref(false)
watch(() => props.icon, () => failed.value = false)
</script>

<template>
  <span class="redemption">
    <template v-if="author">{{ author }}{{ ' ' }}</template>{{ t('Redeemed “{reward}”', {reward:reward.title}) }}
    <span class="redemption-cost" role="img" :aria-label="t('{points} channel points', {points:reward.cost})">
      <img v-if="icon && !failed" :src="icon" alt="" @error="failed = true">
      <Coins v-else :size="16" aria-hidden="true"/>{{ reward.cost }}
    </span>
  </span>
</template>

<style scoped>
.redemption.chat-redemption-header { display:block; color:var(--text); }
.redemption-cost { display:inline-block; margin-inline-start:4px; }
.redemption-cost :is(img, svg) { vertical-align:middle; margin-inline-end:4px; }
.redemption-cost img { width:16px; height:16px; }
.redemption-cost svg { color:var(--notice-accent); }
</style>
