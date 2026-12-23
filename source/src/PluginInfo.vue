<script setup lang="ts">
import { Radio } from 'pulsoicon-vue/icons/radio'
import { MessageCircle } from 'pulsoicon-vue/icons/message-circle'
import PluginChecksum from './PluginChecksum.vue'
import { t } from './i18n'

export type Description = { id:string; packageSha256?:string|null; author?:string|null; requires?:string|null; name:string; version:string; description:string; notice:string; privacy:string; permissions:{id:string; text:string}[] }
defineProps<{ info:Description; error?:string; additional?:boolean }>()
</script>

<template>
  <div class="plugin-meta">
    <span>{{ t('Plugin author') }} · <bdi>{{ info.author || t('Not provided') }}</bdi></span>
    <span>{{ t('Version') }} · {{ info.version }}</span>
    <span v-if="info.requires" class="plugin-requires">{{ t('Needs CasterWall {a} or later', { a: info.requires }) }}</span>
    <slot/>
  </div>
  <p v-if="error" class="plugin-error">{{ error }}</p>
  <PluginChecksum :key="info.packageSha256 ?? info.id" :sha256="info.packageSha256" />
  <p v-if="info.description">{{ info.description }}</p>
  <slot name="setup"/>
  <h2>{{ additional ? t('New permissions') : t('Permissions') }}</h2>
  <ul class="plugin-permissions">
    <li v-for="line in info.permissions" :key="line.id">
      <div v-if="line.id === 'follows'" class="capability"><Radio :size="18"/><div>{{ t('Live follows') }}<small>{{ line.text }}</small></div></div>
      <div v-else-if="line.id === 'chat'" class="capability"><MessageCircle :size="18"/><div>{{ t('Read and send chat') }}<small>{{ line.text }}</small></div></div>
      <template v-else>{{ line.text }}</template>
    </li>
  </ul>
  <template v-if="info.notice">
    <h2>{{ t('Important information') }}</h2>
    <p class="plugin-notice">{{ info.notice }}</p>
  </template>
  <section v-if="info.privacy" class="plugin-privacy">
    <h2>{{ t('Privacy notice') }}</h2>
    <p>{{ info.privacy }}</p>
  </section>
</template>

<style scoped>
li:has(.capability) { list-style:none; margin-left:-18px; padding:7px 0; }
.capability { display:flex; gap:8px; align-items:flex-start; }
.capability svg { flex:none; }
.capability small { display:block; color:var(--muted); }
</style>
