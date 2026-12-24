<script setup lang="ts">
import { Star } from 'pulsoicon-vue/icons/star'
import { X } from 'pulsoicon-vue/icons/x'
import { t } from './i18n'
import { openStarRepository, setStarReminder, snoozeStarReminder } from './starReminder'

</script>

<template>
  <aside class="app-notice star-reminder" :aria-label="t('GitHub star reminder')" @keydown.esc.prevent.stop="snoozeStarReminder">
    <p>{{ t('Enjoying CasterWall? Give it a star on GitHub') }}</p>
    <div class="star-reminder-actions">
      <button type="button" class="star-reminder-open" :aria-label="t('Star on GitHub · Opens in the system browser')" :title="t('Star on GitHub · Opens in the system browser')" @click="openStarRepository"><Star :size="18" aria-hidden="true"/></button>
      <button type="button" class="star-reminder-disable" @click="setStarReminder(false)">{{ t('Don\'t show again') }}</button>
    </div>
    <button type="button" class="star-reminder-close" :aria-label="t('Close')" :title="t('Close')" @click="snoozeStarReminder"><X :size="16" aria-hidden="true"/></button>
  </aside>
</template>

<style scoped>
.star-reminder { display:grid; grid-template-columns:minmax(0,1fr) auto; column-gap:8px; align-items:start; }
.star-reminder p { margin:3px 0 7px; overflow-wrap:anywhere; }
.star-reminder button { display:grid; place-items:center; min-width:28px; min-height:28px; padding:3px 7px; }
.star-reminder-close, .star-reminder-disable { background:transparent; border:1px solid transparent; color:var(--muted); }
.star-reminder button:hover { background:var(--control-hover); color:var(--accent); }
.star-reminder-close { grid-area:1 / 2; }
.star-reminder-actions { grid-area:2 / 1 / 3 / -1; display:flex; flex-wrap:wrap; gap:7px; justify-content:flex-end; }
.star-reminder .star-reminder-open { min-width:36px; color:var(--accent); }
.star-reminder-open svg { fill:var(--accent); stroke:var(--accent); }
:global(body:has(dialog[open], .raid-invitations, .whisper-toast, #notifications, #whispers) .star-reminder) { display:none; }
@media (max-width: 680px) {
  :global(body:has(.wall-row > .chat-pane:not([inert])) .star-reminder) { display:none; }
}
</style>
