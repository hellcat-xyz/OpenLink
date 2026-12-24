import { useSyncExternalStore } from "react";

/**
 * A minimal external store. Components subscribe to a selected slice, so an update re-renders
 * only the components whose slice changed (compared with Object.is).
 */
export function createStore<T>(initial: T) {
  let state = initial;
  const listeners = new Set<() => void>();
  const get = () => state;
  const set = (update: Partial<T> | ((current: T) => Partial<T>)) => {
    const patch = typeof update === "function" ? update(state) : update;
    state = { ...state, ...patch };
    listeners.forEach((listener) => listener());
  };
  const subscribe = (listener: () => void) => {
    listeners.add(listener);
    return () => listeners.delete(listener);
  };
  function useStore<S>(selector: (state: T) => S): S {
    return useSyncExternalStore(subscribe, () => selector(state));
  }
  return { get, set, subscribe, useStore };
}
