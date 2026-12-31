package platform

import "strings"

// languageTag turns a system locale such as es_AR.UTF-8 or en_US@calendar=buddhist into
// the tag browsers use. The C and POSIX locales have none.
func languageTag(locale string) string {
	locale, _, _ = strings.Cut(locale, ".")
	locale, _, _ = strings.Cut(locale, "@")
	if locale == "C" || locale == "POSIX" {
		return ""
	}
	return strings.ReplaceAll(locale, "_", "-")
}
