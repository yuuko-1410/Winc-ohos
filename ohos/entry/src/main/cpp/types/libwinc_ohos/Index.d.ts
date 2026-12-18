// NAPI module exported by libwinc_ohos.so. Named exports only.
export const start: (filesDir: string, density: number) => void;
export const setDensity: (density: number) => void;
export const resize: (widthVp: number, heightVp: number, density: number) => void;
export const axis: (dx: number, dy: number, x: number, y: number, phase: number, mouseWheel: number) => void;
export const saveSession: () => void;
export const version: () => string;
export const setPickerListener: (cb: (request: string) => void) => void;
export const setWakeListener: (cb: () => void) => void;
export const tick: () => void;
export const pickerResult: (id: number, uri: string) => void;
export const setImeListener: (cb: (state: string) => void) => void;
export const setSystemListener: (cb: (request: string) => void) => void;
export const setComposing: (composing: number) => void;
export const imePreedit: (text: string) => void;
export const imeCommit: (text: string) => void;
export const keyEvent: (code: number, action: number, modifiers: number) => void;
export const setClipboardListener: (cb: (event: string) => void) => void;
export const submitClipboardText: (text: string) => void;
