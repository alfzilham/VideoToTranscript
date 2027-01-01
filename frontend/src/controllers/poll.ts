/** Ask for a job's status until it is finished. Returns a function that stops. */
export function poll<T>(options: {
  interval: number;
  read: () => Promise<T>;
  /** True when no further polling is needed. */
  handle: (status: T) => Promise<boolean>;
  fail: (cause: unknown) => void;
}): () => void {
  let live = true;
  let failures = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const tick = async () => {
    try {
      const status = await options.read();
      if (!live || (await options.handle(status))) return;
      failures = 0;
    } catch (cause) {
      if (!live) return;
      failures += 1;
      if (failures >= 4) return options.fail(cause);
    }
    if (live) timer = setTimeout(tick, options.interval);
  };
  void tick();
  return () => {
    live = false;
    clearTimeout(timer);
  };
}
