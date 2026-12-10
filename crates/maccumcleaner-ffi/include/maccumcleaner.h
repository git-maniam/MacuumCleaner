#ifndef MACCUMCLEANER_H
#define MACCUMCLEANER_H

#include <stdbool.h>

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
 * The skip list at <root>/Library/Application Support/MaccumCleaner/skip_list.txt
 * is re-checked; any skip-listed item refuses the whole call.
 * -> {"removed":[...],"skipped":[...],"freed_bytes":N} */
char *mc_remove(const char *items_json, const char *root, bool move_to_trash);

/* Frees a string returned by this library. NULL is a no-op. */
void mc_free_string(char *s);

#ifdef __cplusplus
}
#endif

#endif
