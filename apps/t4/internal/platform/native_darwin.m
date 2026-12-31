//go:build darwin && !ios && cgo

#import <AppKit/AppKit.h>

// WKWebView reads these once, when its first text field appears. They belong to T4 only.
void t4DisableTextCorrections(void) {
	NSUserDefaults *defaults = [NSUserDefaults standardUserDefaults];
	for (NSString *key in @[
		@"WebAutomaticSpellingCorrectionEnabled", @"WebContinuousSpellCheckingEnabled",
		@"WebGrammarCheckingEnabled", @"WebAutomaticQuoteSubstitutionEnabled",
		@"WebAutomaticDashSubstitutionEnabled", @"WebAutomaticTextReplacementEnabled",
		@"WebAutomaticLinkDetectionEnabled",
		@"NSAutomaticSpellingCorrectionEnabled", @"NSAutomaticCapitalizationEnabled",
		@"NSAutomaticPeriodSubstitutionEnabled", @"NSAutomaticQuoteSubstitutionEnabled",
		@"NSAutomaticDashSubstitutionEnabled", @"NSAutomaticTextReplacementEnabled",
		@"NSAutomaticTextCompletionEnabled", @"NSAutomaticInlinePredictionEnabled"
	]) [defaults setBool:NO forKey:key];
}

void t4SetAppearance(int mode) {
	dispatch_async(dispatch_get_main_queue(), ^{
		NSAppearanceName name = mode == 1 ? NSAppearanceNameAqua : NSAppearanceNameDarkAqua;
		NSApp.appearance = mode == 0 ? nil : [NSAppearance appearanceNamed:name];
	});
}

void t4SetBadge(int count) {
	dispatch_async(dispatch_get_main_queue(), ^{
		NSApp.dockTile.badgeLabel = count > 0 ? [NSString stringWithFormat:@"%d", count] : nil;
	});
}

int t4WriteClipboardPNG(const void *bytes, int length) {
	NSData *data = [NSData dataWithBytes:bytes length:length];
	NSPasteboard *board = NSPasteboard.generalPasteboard;
	[board clearContents];
	return [board setData:data forType:NSPasteboardTypePNG] ? 1 : 0;
}

// The caller frees the result.
char *t4PreferredLanguages(void) {
	return strdup([[NSLocale preferredLanguages] componentsJoinedByString:@"\n"].UTF8String);
}

// The caller frees the result.
char *t4SystemLocale(void) {
	return strdup(NSLocale.currentLocale.localeIdentifier.UTF8String);
}

// The caller frees the result.
char *t4TitleBarDoubleClick(void) {
	NSString *action = [NSUserDefaults.standardUserDefaults stringForKey:@"AppleActionOnDoubleClick"];
	return strdup((action ?: @"").UTF8String);
}
