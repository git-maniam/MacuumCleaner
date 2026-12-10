#ifndef MACUUMCLEANER_H
#define MACUUMCLEANER_H

#include <stdbool.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* All functions return a heap-allocated, NUL-terminated UTF-8 JSON string that
 * the caller must release with mc_free_string. Failures return {"error":"..."}.
 * Inputs are NUL-terminated UTF-8; NULL or invalid input yields an error JSON.
 *
 * Scanner ids: cleanup.caches, cleanup.logs, cleanup.trash,
 * cleanup.updater_leftovers, cleanup.unused_languages, duplicates,
 * hidden_files, file_manager.biggest_files, browser_extensions. */

/* -> {"id","title","items":[{"path","size","kind","reason","safe_to_remove",
 *    "modified_at"}],"total_size","scanned_paths","duration_ms"} */
char *mc_scan(const char *scanner_id, const char *root);

/* -> {"total_bytes","used_bytes","free_bytes","reclaimable_estimate_bytes",
 *    "category_breakdown":[{"name","bytes"}]} */
char *mc_overview(const char *root);

/* items_json: array of objects with at least "path" (the "items" of mc_scan).
 * The skip list at <root>/Library/Application Support/MacuumCleaner/skip_list.txt
 * is re-checked; any skip-listed item refuses the whole call.
 * -> {"removed":[...],"skipped":[...],"freed_bytes":N} */
char *mc_remove(const char *items_json, const char *root, bool move_to_trash);

/* -> {"status":"granted|denied|unknown","explanation","hint"} */
char *mc_fda_status(void);

/* -> {"apps":[{"name","bundle_id","version","bundle_path","size"}]} */
char *mc_list_apps(const char *root);

/* Leftovers of the app at bundle_path (must be one returned by mc_list_apps).
 * -> same report shape as mc_scan */
char *mc_leftovers(const char *bundle_path, const char *root);

/* Background scans. mc_scan_start -> {"handle":N}
 * mc_scan_status -> {"state":"running|done|cancelled|error","scanned":N,"error"?}
 * mc_scan_result -> report JSON (same shape as mc_scan); removes the job; error
 *   if the scan is not done. mc_scan_cancel -> {"ok":true}; sets the cancel
 *   flag and removes the job (the handle is invalid afterwards). */
char *mc_scan_start(const char *scanner_id, const char *root);
char *mc_scan_status(uint64_t handle);
char *mc_scan_result(uint64_t handle);
char *mc_scan_cancel(uint64_t handle);

/* Moves a *.app bundle (directly inside <root>/Applications or /Applications)
 * plus leftovers_json (array of {"path"}, inside root) to <root>/.Trash.
 * -> same shape as mc_remove */
char *mc_remove_app(const char *bundle_path, const char *leftovers_json,
                    const char *root, bool move_to_trash);

/* Launch agents/daemons: JSON array of
 *   {"label","program"(string|null),"run_at_load","source_dir","plist_path"}.
 * root NULL or "" = $HOME. */
char *mc_login_items(const char *root);

/* {"page_size","free_bytes","active_bytes","inactive_bytes","wired_bytes","compressed_bytes"} */
char *mc_memory_stats(void);

/* Size tree (max_depth capped at 6; top 50 children per node, rest folded into
 * an "Other" node): {"path","name","size","is_dir","is_other","children":[...]}.
 * root NULL or "" = $HOME. Synchronous. */
char *mc_disk_map(const char *root, uint32_t max_depth);

/* Frees a string returned by this library. NULL is a no-op. */
void mc_free_string(char *s);

/* Like mc_remove_app, but moves the .app with administrator rights (system password prompt). */
char *mc_remove_app_admin(const char *bundle_path, const char *leftovers_json, const char *root);

/* Batch: moves all listed .app bundles with ONE admin prompt. apps_json = [{"bundle_path":...,"leftovers":[ScanItem...]}] */
char *mc_remove_apps_admin(const char *apps_json, const char *root);

/* Permanently deletes items already inside <root>/.Trash with one admin prompt. items_json = [ScanItem...] */
char *mc_delete_trash_admin(const char *items_json, const char *root);

#ifdef __cplusplus
}
#endif

#endif
