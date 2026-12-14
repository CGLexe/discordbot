<script lang="ts">
  import { coverColors, coverInitial } from '../artwork';

  type Props = { title?: string; author?: string; size?: number };
  let { title = '', author = '', size = 36 }: Props = $props();

  const colors = $derived(coverColors(title, author));
</script>

<!-- Portada generada: gradiente determinista y la inicial, sin imágenes externas. -->
<span
  class="cover"
  aria-hidden="true"
  style:width={`${size}px`}
  style:height={`${size}px`}
  style:font-size={`${Math.round(size / 2.4)}px`}
  style:background={`linear-gradient(135deg, ${colors[0]}, ${colors[1]})`}
>{coverInitial(title)}</span>

<style>
  .cover {
    display: grid; place-items: center; flex-shrink: 0;
    border-radius: 9px; color: #1a0f05; font-weight: 700;
    text-shadow: 0 1px 2px rgba(255, 255, 255, 0.25);
    user-select: none;
  }
</style>
