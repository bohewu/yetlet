import { createApp } from "vue";
import ReviewTracker from "./ReviewTracker.vue";

export function mount(target, count) {
  const app = createApp(ReviewTracker, { count });
  app.mount(target);
  return { dispose: () => app.unmount() };
}
