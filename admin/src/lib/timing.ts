// Every delay of the admin, in one place. Other modules take their delays from here.

/** The debounce of preview updates. */
export const PREVIEW_UPDATE_DEBOUNCE_MS = 150;
/** The debounce of an autosave in the autosave-and-reload preview. */
export const PREVIEW_AUTOSAVE_DEBOUNCE_MS = 1000;
/** How long the preview waits for its ready message. */
export const PREVIEW_READY_TIMEOUT_MS = 10000;
/** How long the first preview update waits for the references it needs. */
export const PREVIEW_FIRST_REFS_WAIT_MS = 1000;
/** The debounce of the relation and link pickers' search. */
export const PICKER_SEARCH_DEBOUNCE_MS = 250;
/** The debounce of the command palette's search. */
export const PALETTE_SEARCH_DEBOUNCE_MS = 150;
/** How often a dirty form writes its local backup. */
export const BACKUP_INTERVAL_MS = 2000;
/** How old a local backup may get, in days. */
export const BACKUP_MAX_AGE_DAYS = 7;
/** How long a navigation is pending before the next screen's skeleton shows. */
export const PENDING_SKELETON_MS = 300;
/** The debounce of a UI state write, per key. */
export const UI_STATE_DEBOUNCE_MS = 500;
/** Within this window after a reload for a failed chunk, another failure shows the crash screen. */
export const CHUNK_RELOAD_WINDOW_MS = 10000;
/** Without activity for this long, the presence poller pauses until the next activity. */
export const PRESENCE_IDLE_MS = 600000;
/** Hidden for this long, the presence poller pauses until the next activity. */
export const PRESENCE_HIDDEN_GRACE_MS = 120000;
/** While files of an upload queue keep finishing, their held reloads run at most this often. */
export const UPLOAD_RELOAD_INTERVAL_MS = 2000;
/** A PUT of an upload that reports no progress for this long is aborted and its file fails. */
export const UPLOAD_STALL_TIMEOUT_MS = 60000;
