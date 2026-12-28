/* The tagged Swift preview supplies its own terminal content. Keep its service
 * boundary offline, including requests made by sheets when they appear. */
#include "jam.h"
#include <stdlib.h>
#include <string.h>
extern char *design_reply(const char *service, const char *request);
void jam_free(char *p) { free(p); }
char *jam_log_record(const char *message, bool warning) { return strdup(message); }
#define SERVICE(name) char *jam_##name(const char *r) { return design_reply(#name, r); }
SERVICE(config)
SERVICE(request)
SERVICE(remote)
SERVICE(agent_integrations)
SERVICE(server)
SERVICE(upgrade)
uint8_t jam_upgrade_download_percent(void) { return 42; }
char *jam_request_endpoint(const char *e, const char *r) { return jam_request(r); }
char *jam_configured_usage_reset(const char *p, const char *r) { return design_reply("reset", r); }
char *jam_start(const char *p) { abort(); }
void *jam_view_new(void *v, const char *p, uint32_t w, uint32_t h) { abort(); }
void jam_view_invalidate(void *v) {}
void jam_view_set_visible(void *v, bool b) {}
void jam_view_set_colors(void *v, uint32_t f, uint32_t b) {}
void jam_view_drop(void *v) {}
char *jam_view_draw(void *v, uint32_t w, uint32_t h, uint32_t tw, uint32_t th, float s, bool g) { abort(); }
char *jam_view_action(void *v, const char *a, int32_t x, int32_t y) { abort(); }
char *jam_view_find(void *v, const char *r) { abort(); }
