// Se ejecuta aparte, sin iniciar la barra ni el micrófono. El portal de
// archivos se usa cuando así lo indica GTK en el escritorio de la persona.
#include "voz.h"
#include <stdio.h>

// NULL elige archivos. Para una carpeta, "" deja que GTK decida dónde empezar.
int elegir_archivos(const char *carpeta_inicial) {
    const gboolean carpeta = carpeta_inicial != NULL;
    g_set_application_name("T4");
    if (!gtk_init_check(NULL, NULL)) return 1;
    GtkFileChooserNative *dialogo = gtk_file_chooser_native_new(carpeta ? "Choose folder" : "Attach files", NULL,
        carpeta ? GTK_FILE_CHOOSER_ACTION_SELECT_FOLDER : GTK_FILE_CHOOSER_ACTION_OPEN,
        carpeta ? "Choose" : "Attach", "Cancel");
    if (!dialogo) return 1;
    GtkFileChooser *selector = GTK_FILE_CHOOSER(dialogo);
    gtk_file_chooser_set_select_multiple(selector, !carpeta);
    gtk_file_chooser_set_local_only(selector, TRUE);
    if (carpeta && g_path_is_absolute(carpeta_inicial))
        gtk_file_chooser_set_current_folder(selector, carpeta_inicial);
    gtk_native_dialog_set_modal(GTK_NATIVE_DIALOG(dialogo), TRUE);
    int respuesta = gtk_native_dialog_run(GTK_NATIVE_DIALOG(dialogo));
    json_object *archivos = json_object_new_array();
    gboolean valido = archivos && (respuesta == GTK_RESPONSE_CANCEL || respuesta == GTK_RESPONSE_DELETE_EVENT);
    if (archivos && respuesta == GTK_RESPONSE_ACCEPT) {
        GSList *rutas = gtk_file_chooser_get_filenames(selector);
        valido = rutas && (!carpeta || !rutas->next);
        for (GSList *p = rutas; valido && p; p = p->next) {
            const char *ruta = p->data;
            if (!ruta || !g_path_is_absolute(ruta) || !g_utf8_validate(ruta, -1, NULL)) {
                valido = FALSE;
                break;
            }
            json_object *archivo = json_object_new_string(ruta);
            if (!archivo || json_object_array_add(archivos, archivo)) {
                if (archivo) json_object_put(archivo);
                valido = FALSE;
            }
        }
        g_slist_free_full(rutas, g_free);
    }
    g_object_unref(dialogo);
    if (valido) {
        const char *json = json_object_to_json_string_ext(archivos, JSON_C_TO_STRING_PLAIN);
        valido = json && puts(json) != EOF && fflush(stdout) == 0;
    }
    if (archivos) json_object_put(archivos);
    return valido ? 0 : 1;
}
