<script setup lang="ts">
import { Check } from 'pulsoicon-vue/icons/check'
import { t } from './i18n'
import type { Roster, WallPartner } from './sharedChat'

defineProps<{ name: string; avatar?: string; roster: Roster; label: string; separators: string[]; unavailable: boolean }>()
const emit = defineEmits<{ add: [login: string] }>()
const action = (partner: WallPartner) => partner.present ? t('Already on the wall') : t('Add stream to wall')
const status = (partner: WallPartner) => partner.live === null ? t('Live status unavailable') : partner.live ? t('Live') : t('Offline')
const image = (partner: WallPartner) => partner.avatar.startsWith('https://static-cdn.jtvnw.net/') ? partner.avatar : ''
</script>

<template>
  <section id="shared-roster" class="shared-roster">
    <h2 :aria-label="label">
      <template v-for="part in t('{a} is sharing chat with {b}').split(/(\{[ab]\})/)">
        <span v-if="part === '{a}'" class="named"><span class="avatar">{{ name.slice(0,1) }}<img v-if="avatar" :src="avatar" alt="" referrerpolicy="no-referrer" @error="($event.target as HTMLImageElement).hidden = true"></span>{{ name }}</span>
        <template v-else-if="part === '{b}'">
          <template v-for="(partner,index) in roster.partners" :key="partner.login">
            {{ separators[index-1] ?? '' }}<span class="named"><span class="avatar">{{ partner.name.slice(0,1) }}<img v-if="image(partner)" :src="image(partner)" alt="" referrerpolicy="no-referrer" @error="($event.target as HTMLImageElement).hidden = true"></span>{{ partner.name }}</span>
          </template>
        </template>
        <template v-else>{{ part }}</template>
      </template>
    </h2>
    <div v-for="partner in roster.partners" :key="partner.login" class="partner">
      <button class="identity" type="button" :aria-disabled="unavailable || partner.present" :aria-label="[partner.name,status(partner),action(partner)].join(' · ')" @click="!unavailable && !partner.present && emit('add', partner.login)">
        <span class="avatar">{{ partner.name.slice(0,1) }}<img v-if="image(partner)" :src="image(partner)" alt="" referrerpolicy="no-referrer" @error="($event.target as HTMLImageElement).hidden = true"></span>
        <span><b>{{ partner.name }}</b><small :class="{live: partner.live}">{{ status(partner) }}{{ partner.present ? ' · ' + action(partner) : '' }}</small></span>
      </button>
      <button class="action" type="button" :disabled="unavailable || partner.present" :title="action(partner)" :aria-label="action(partner) + ' · ' + partner.name" @click="emit('add', partner.login)">
        <Check v-if="partner.present" :size="17" aria-hidden="true"/>
        <svg v-else width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" aria-hidden="true">
          <rect x="3" y="5" width="18" height="14" rx="2"/><path d="M12 9v6M9 12h6"/>
        </svg>
      </button>
    </div>
  </section>
</template>

<style scoped>
.shared-roster { position:absolute; top:calc(100% - 1px); right:11px; z-index:5; max-height:min(55vh,420px); overflow:auto; padding:8px; border:1px solid var(--border); background:var(--surface); border-radius:8px; box-shadow:0 6px 18px var(--overlay); font-size:13px; overflow-wrap:anywhere }
h2 { font-size:13px; margin:3px 5px 7px; line-height:1.7 }
.named { display:inline-block; max-width:100% }
.avatar { display:inline-grid; width:28px; height:28px; color:var(--text); font-weight:650 }
.named .avatar { width:16px; height:16px; font-size:10px; vertical-align:middle; margin-inline-end:3px }
.partner { display:flex; align-items:center; gap:4px; border-radius:5px }
.partner:hover { background:var(--channel-row-hover) }
button { border:0; background:transparent; color:var(--text); padding:0 }
button:disabled, button[aria-disabled=true] { opacity:1; cursor:default }
button:enabled:not([aria-disabled=true]):hover { background:var(--selected-surface) }
.identity { display:flex; flex:1; gap:8px; align-items:center; text-align:left; padding:6px; min-width:0 }
.identity small { display:block; color:var(--muted); font-size:11px }
.live::before { content:''; display:inline-block; width:6px; height:6px; border-radius:50%; background:var(--live-indicator); margin-inline-end:4px; vertical-align:2px }
.action { display:grid; place-items:center; width:29px; height:29px; margin-right:4px; color:var(--text) }
</style>
