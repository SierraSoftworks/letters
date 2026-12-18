<!--
  A screenshot from assets/screenshots, which the site's config copies into
  public/screenshots. Each is drawn in both themes at twice the size it is shown.

    <Screenshot name="editor" alt="A document open in Letters" />
-->
<template>
    <figure class="screenshot">
        <img v-for="theme in themes" :key="theme" :class="`screenshot__${theme}`"
            :src="src(theme)" :alt="alt" />
        <figcaption v-if="$slots.default"><slot /></figcaption>
    </figure>
</template>

<script setup lang="ts">
import { withBase } from "vuepress/client";

const props = defineProps<{ name: string; alt: string }>();
const themes = ["light", "dark"];
const src = (theme: string) => withBase(`/screenshots/${props.name}-${theme}.png`);
</script>
