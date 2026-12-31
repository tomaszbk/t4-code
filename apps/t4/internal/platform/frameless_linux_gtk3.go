//go:build linux && !android && cgo && gtk3 && !purego

package platform

/*
#cgo pkg-config: gtk+-3.0
#include <gtk/gtk.h>

static void applyFrameless(GtkWindow *window) {
    GtkWidget *empty = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 0);
    gtk_widget_set_size_request(empty, 0, 0);
    gtk_widget_set_no_show_all(empty, TRUE);
    gtk_widget_hide(empty);
    gtk_window_set_titlebar(window, empty);
    gtk_window_set_decorated(window, FALSE);
}
*/
import "C"

import "unsafe"

const UseLinuxFrameless = true

// ApplyLinuxFrameless selects client-side decorations before KWin sees the surface.
func ApplyLinuxFrameless(window unsafe.Pointer) {
	if window != nil {
		C.applyFrameless((*C.GtkWindow)(window))
	}
}
