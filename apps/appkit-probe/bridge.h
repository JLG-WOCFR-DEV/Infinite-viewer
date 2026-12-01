#include <stdbool.h>
typedef struct IVProbe IVProbe;
IVProbe *iv_probe_create(void *ns_view);
bool iv_probe_present(IVProbe *probe, float width, float height, float scale);
bool iv_probe_verify(IVProbe *probe);
void iv_probe_drop(IVProbe *probe);
