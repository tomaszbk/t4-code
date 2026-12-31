package t3

import (
	"cmp"
	"encoding/json"
	"fmt"
	"net/url"
	"regexp"
	"sort"
	"strings"
	"unicode/utf16"
)

// PairingLink holds the parsed server base URL and single-use bootstrap token.
type PairingLink struct {
	BaseURL string
	Token   string
}

// ParsePairingLink parses both direct (`http://host:3773/pair#token=...`) and web (`https://...?host=...&token=...`) links.
func ParsePairingLink(raw string) (*PairingLink, error) {
	raw = strings.TrimSpace(raw)
	if raw == "" {
		return nil, fmt.Errorf("empty pairing link")
	}
	u, err := url.Parse(raw)
	if err != nil {
		return nil, fmt.Errorf("invalid URL: %w", err)
	}
	fragParams, _ := url.ParseQuery(u.Fragment)
	queryParams := u.Query()

	token := fragParams.Get("token")
	if token == "" {
		token = queryParams.Get("token")
	}
	if token == "" {
		return nil, fmt.Errorf("pairing link missing token")
	}

	target := queryParams.Get("host")
	if target == "" {
		target = raw
	}
	base, err := NormalizeBaseURL(target)
	if err != nil {
		return nil, err
	}
	return &PairingLink{BaseURL: base, Token: token}, nil
}

// NormalizeBaseURL extracts `scheme://host[:port]` without path, query, or trailing slash.
func NormalizeBaseURL(raw string) (string, error) {
	u, err := url.Parse(strings.TrimSpace(raw))
	if err != nil {
		return "", err
	}
	if (u.Scheme != "http" && u.Scheme != "https") || u.Host == "" {
		return "", fmt.Errorf("unsupported T3 server URL: %q", raw)
	}
	return u.Scheme + "://" + u.Host, nil
}

// ApplyTextDeltaUTF16 applies a T3 `text-delta` chunk at a UTF-16 code unit offset (matching JS/T3).
func ApplyTextDeltaUTF16(text string, utf16Offset int, chunk string) (string, bool) {
	if utf16Offset < 0 {
		return text, false
	}
	units := 0
	byteIdx := 0
	for byteIdx < len(text) && units < utf16Offset {
		r, size := decodeRuneInString(text[byteIdx:])
		if r > 0xFFFF {
			units += 2
		} else {
			units += 1
		}
		byteIdx += size
	}
	if units != utf16Offset {
		// Fallback: if offset matches UTF-16 length of full text, append cleanly.
		if len(utf16.Encode([]rune(text))) == utf16Offset {
			return text + chunk, true
		}
		return text, false
	}
	return text[:byteIdx] + chunk, true
}

func decodeRuneInString(s string) (rune, int) {
	for _, r := range s {
		return r, len(string(r))
	}
	return 0, 0
}

// --- Effect-RPC envelope builders ---

func BuildRPCRequest(id string, tag string, payload any) ([]byte, error) {
	env := map[string]any{
		"_tag":    "Request",
		"id":      id,
		"tag":     tag,
		"payload": payload,
		"headers": []any{},
	}
	return json.Marshal(env)
}

func BuildRPCAck(requestID string) []byte {
	b, _ := json.Marshal(map[string]any{
		"_tag":      "Ack",
		"requestId": requestID,
	})
	return b
}

func BuildRPCInterrupt(requestID string) []byte {
	b, _ := json.Marshal(map[string]any{
		"_tag":      "Interrupt",
		"requestId": requestID,
	})
	return b
}

// --- Command payload builders (matching t4-blood/src/protocolo.blood) ---

type DispatchMessageInput struct {
	CommandID      string
	ThreadID       string
	MessageID      string
	Text           string
	Attachments    []Attachment
	ContextRecords []json.RawMessage
	Model          *ModelSelection
	Delivery       string // "auto" | "steer" | "queue"
	FreshContext   bool
}

func encodeAttachments(attachments []Attachment) []map[string]any {
	atts := make([]map[string]any, 0, len(attachments))
	for _, a := range attachments {
		typ := "file"
		if a.IsImage {
			typ = "image"
		}
		atts = append(atts, map[string]any{
			"type":      typ,
			"id":        a.ID,
			"name":      a.Name,
			"mimeType":  a.MimeType,
			"sizeBytes": a.SizeBytes,
		})
	}
	return atts
}

func BuildMessageDispatch(in DispatchMessageInput) map[string]any {
	cmd := map[string]any{
		"type":            "message.dispatch",
		"commandId":       in.CommandID,
		"threadId":        in.ThreadID,
		"messageId":       in.MessageID,
		"createdBy":       "user",
		"interactionMode": "default",
		"creationSource":  "web",
		"text":            in.Text,
		"attachments":     encodeAttachments(in.Attachments),
	}
	if len(in.ContextRecords) > 0 {
		cmd["context"] = map[string]any{
			"version": 1,
			"records": in.ContextRecords,
		}
	}
	if in.Model != nil && in.Model.InstanceID != "" && in.Model.Model != "" {
		cmd["modelSelection"] = encodeModelSelection(*in.Model)
	}
	if in.FreshContext {
		cmd["freshContext"] = true
	}
	switch in.Delivery {
	case "steer":
		cmd["dispatchMode"] = map[string]any{"type": "start_immediately"}
		cmd["deliveryIntent"] = "steer"
	case "queue":
		cmd["dispatchMode"] = map[string]any{"type": "queue_after_active"}
	default:
		cmd["dispatchMode"] = map[string]any{"type": "start_immediately"}
		cmd["deliveryIntent"] = "auto"
	}
	return cmd
}

type LaunchThreadInput struct {
	CommandID      string
	ThreadID       string
	ProjectID      string
	MessageID      string
	Title          string
	Text           string
	Attachments    []Attachment
	ContextRecords []json.RawMessage
	Model          ModelSelection
	RuntimeMode    string
}

func BuildLaunchThread(in LaunchThreadInput) map[string]any {
	title := strings.TrimSpace(in.Title)
	if title == "" {
		title = firstNonEmptyLine(in.Text)
	}
	if title == "" {
		title = "New thread"
	}
	if runes := []rune(title); len(runes) > 50 {
		title = string(runes[:50])
	}
	mode := in.RuntimeMode
	if mode == "" {
		mode = "full-access"
	}
	initialMsg := map[string]any{
		"messageId":   in.MessageID,
		"text":        in.Text,
		"attachments": encodeAttachments(in.Attachments),
	}
	if len(in.ContextRecords) > 0 {
		initialMsg["context"] = map[string]any{
			"version": 1,
			"records": in.ContextRecords,
		}
	}
	return map[string]any{
		"commandId":         in.CommandID,
		"creationSource":    "web",
		"threadId":          in.ThreadID,
		"projectId":         in.ProjectID,
		"title":             title,
		"generateTitle":     true,
		"modelSelection":    encodeModelSelection(in.Model),
		"runtimeMode":       mode,
		"interactionMode":   "default",
		"workspaceStrategy": map[string]any{"type": "project_root"},
		"initialMessage":    initialMsg,
	}
}

func BuildRunInterrupt(commandID, threadID, runID string) map[string]any {
	return map[string]any{
		"type":      "run.interrupt",
		"commandId": commandID,
		"threadId":  threadID,
		"runId":     runID,
		"holdQueue": true,
	}
}

func BuildThreadStop(commandID, threadID string) map[string]any {
	return map[string]any{
		"type":      "thread.stop",
		"commandId": commandID,
		"threadId":  threadID,
	}
}

func BuildSetModelSelection(commandID, threadID string, sel ModelSelection) map[string]any {
	return map[string]any{
		"type":           "thread.model-selection.set",
		"commandId":      commandID,
		"threadId":       threadID,
		"modelSelection": encodeModelSelection(sel),
	}
}

func BuildSetRuntimeMode(commandID, threadID, mode string) map[string]any {
	return map[string]any{
		"type":        "thread.runtime-mode.set",
		"commandId":   commandID,
		"threadId":    threadID,
		"runtimeMode": mode,
	}
}

func BuildRespondApproval(commandID, threadID, requestID, decision string) map[string]any {
	return map[string]any{
		"type":      "runtime-request.respond",
		"commandId": commandID,
		"threadId":  threadID,
		"requestId": requestID,
		"decision":  decision,
	}
}

func BuildRespondQuestions(commandID, threadID, requestID string, answers map[string]any) map[string]any {
	return map[string]any{
		"type":      "runtime-request.respond",
		"commandId": commandID,
		"threadId":  threadID,
		"requestId": requestID,
		"answers":   answers,
	}
}

func encodeModelSelection(sel ModelSelection) map[string]any {
	out := map[string]any{
		"instanceId": sel.InstanceID,
		"model":      sel.Model,
	}
	if len(sel.Options) > 0 {
		opts := make([]map[string]any, 0, len(sel.Options))
		for _, o := range sel.Options {
			opts = append(opts, map[string]any{"id": o.ID, "value": o.Value})
		}
		out["options"] = opts
	}
	return out
}

// --- JSON helpers & parsers ---

func strField(m map[string]any, key string) string {
	if m == nil {
		return ""
	}
	if v, ok := m[key].(string); ok {
		return v
	}
	return ""
}

func boolField(m map[string]any, key string) bool {
	if m == nil {
		return false
	}
	if v, ok := m[key].(bool); ok {
		return v
	}
	return false
}

func u64Field(m map[string]any, key string) uint64 {
	if m == nil {
		return 0
	}
	if v, ok := m[key].(float64); ok && v > 0 {
		return uint64(v)
	}
	return 0
}

func intField(m map[string]any, key string) int {
	if m == nil {
		return 0
	}
	if v, ok := m[key].(float64); ok {
		return int(v)
	}
	return 0
}

func mapField(m map[string]any, key string) map[string]any {
	if m == nil {
		return nil
	}
	if v, ok := m[key].(map[string]any); ok {
		return v
	}
	return nil
}

func sliceField(m map[string]any, key string) []any {
	if m == nil {
		return nil
	}
	if v, ok := m[key].([]any); ok {
		return v
	}
	return nil
}

func firstNonEmptyLine(s string) string {
	for _, line := range strings.Split(s, "\n") {
		if t := strings.TrimSpace(line); t != "" {
			return t
		}
	}
	return ""
}

func ParseProject(serverID string, m map[string]any) Project {
	p := Project{
		ID:            strField(m, "id"),
		ServerID:      serverID,
		Title:         strField(m, "title"),
		WorkspaceRoot: strField(m, "workspaceRoot"),
		FaviconPath:   strField(m, "faviconPath"),
	}
	if p.Title == "" {
		p.Title = p.WorkspaceRoot
	}
	if icon := mapField(m, "projectIcon"); icon != nil {
		if strField(icon, "kind") == "emoji" {
			p.Icon.Text = strField(icon, "emoji")
		} else {
			p.Icon.Text = strField(icon, "text")
		}
		if p.Icon.Text == "" {
			p.Icon.Text = strField(icon, "monogram")
		}
		p.Icon.Color = strField(icon, "color")
	}
	if repo := mapField(m, "repositoryIdentity"); repo != nil {
		p.RepoRoot = strField(repo, "rootPath")
		p.RepoKey = strField(repo, "canonicalKey")
	}
	for _, raw := range sliceField(m, "scripts") {
		if sm, ok := raw.(map[string]any); ok {
			cmd := strings.TrimSpace(strField(sm, "command"))
			if cmd != "" {
				p.Scripts = append(p.Scripts, ProjectScript{
					ID:           strField(sm, "id"),
					Name:         strField(sm, "name"),
					Command:      cmd,
					StopOnSettle: boolField(sm, "stopOnSettle"),
				})
			}
		}
	}
	return p
}

func ParseModelSelection(m map[string]any) *ModelSelection {
	if m == nil {
		return nil
	}
	inst := strField(m, "instanceId")
	model := strField(m, "model")
	if inst == "" || model == "" {
		return nil
	}
	sel := &ModelSelection{InstanceID: inst, Model: model}
	switch opts := m["options"].(type) {
	case []any:
		for _, item := range opts {
			if om, ok := item.(map[string]any); ok {
				id := strField(om, "id")
				if id != "" && om["value"] != nil {
					sel.Options = append(sel.Options, ModelOptionValue{ID: id, Value: om["value"]})
				}
			}
		}
	case map[string]any:
		for k, v := range opts {
			if v != nil {
				sel.Options = append(sel.Options, ModelOptionValue{ID: k, Value: v})
			}
		}
	}
	return sel
}

func ParseThread(serverID string, m map[string]any) Thread {
	rawStatus := strField(m, "status")
	status := StatusIdle
	switch rawStatus {
	case "running", "starting", "preparing":
		status = StatusWorking
	case "waiting":
		status = StatusWaiting
	case "failed":
		status = StatusFailed
	}
	activeRun := strField(m, "activeRunId")
	if rawStatus == "queued" {
		activeRun = ""
	}
	if status == StatusIdle && activeRun != "" {
		status = StatusWorking
	}
	archived := strField(m, "archivedAt") != "" || strField(m, "deletedAt") != ""
	th := Thread{
		ID:                   strField(m, "id"),
		ServerID:             serverID,
		ProjectID:            strField(m, "projectId"),
		Title:                strField(m, "title"),
		Status:               status,
		ActiveRunID:          activeRun,
		LatestRunID:          strField(m, "latestRunId"),
		LatestRunStatus:      rawStatus,
		RunningSubagentCount: intField(m, "runningSubagentCount"),
		UpdatedAt:            strField(m, "updatedAt"),
		CreatedAt:            strField(m, "createdAt"),
		LatestRunCompletedAt: strField(m, "latestRunCompletedAt"),
		LastVisitedAt:        strField(m, "lastVisitedAt"),
		Archived:             archived,
		Hidden:               archived,
		Settled:              strField(m, "settledOverride") == "settled",
		PinnedAt:             strField(m, "pinnedAt"),
		PinOrderKey:          strField(m, "pinOrderKey"),
		SnoozedUntil:         strField(m, "snoozedUntil"),
		SnoozedAt:            strField(m, "snoozedAt"),
		RuntimeMode:          strField(m, "runtimeMode"),
		WorktreePath:         strField(m, "worktreePath"),
		Branch:               strField(m, "branch"),
		ModelSelection:       ParseModelSelection(mapField(m, "modelSelection")),
	}
	if th.Title == "" {
		th.Title = "Untitled thread"
	}
	if pr := mapField(m, "pendingRuntimeRequest"); pr != nil {
		if strField(pr, "kind") == "user_input" {
			th.Status = StatusQuestion
		} else {
			th.Status = StatusPermission
		}
		th.PendingRequestID = strField(pr, "id")
	}
	if lin := mapField(m, "lineage"); lin != nil {
		isSub := strField(lin, "relationshipToParent") == "subagent"
		isSide := boolField(lin, "sideChat")
		th.IsSubagent = isSub
		th.IsSideChat = isSide
		if isSub || isSide || boolField(lin, "workflowStep") {
			th.Hidden = true
		}
		if isSub || isSide {
			th.ParentThreadID = strField(lin, "parentThreadId")
		}
	}
	if df := mapField(m, "delegatedFrom"); df != nil {
		th.IsSubagent = true
		th.Hidden = true
		if pid := strField(df, "threadId"); pid != "" {
			th.ParentThreadID = pid
		}
		if eid := strField(df, "environmentId"); eid != "" {
			th.ParentServerID = eid
		}
	}
	if hf := mapField(m, "handoff"); hf != nil && strField(hf, "state") == "departed" {
		th.Hidden = true
	}
	if strings.HasPrefix(th.ID, "thread:delegated-task:") || strField(m, "creationSource") == "subagent" {
		th.IsSubagent = true
		th.Hidden = true
	}
	for _, raw := range sliceField(m, "pendingBackgroundTasks") {
		if tm, ok := raw.(map[string]any); ok {
			bt := BackgroundTask{
				TaskID:          strField(tm, "taskId"),
				Kind:            strField(tm, "kind"),
				Description:     strings.TrimSpace(strField(tm, "description")),
				ChildThreadID:   strField(tm, "childThreadId"),
				Awaited:         boolField(tm, "awaited"),
				NeedsUserAction: boolField(tm, "needsUserAction"),
			}
			if rc := mapField(tm, "remoteChild"); rc != nil {
				bt.ChildThreadID = strField(rc, "threadId")
				bt.ChildServerID = strField(rc, "environmentId")
			}
			th.PendingBackgroundTasks = append(th.PendingBackgroundTasks, bt)
		}
	}
	return th
}

func ParseSubagent(m map[string]any) Subagent {
	childID := strField(m, "childThreadId")
	childServer := ""
	childServerLabel := ""
	if rc := mapField(m, "remoteChild"); rc != nil {
		childID = strField(rc, "threadId")
		childServer = strField(rc, "environmentId")
		childServerLabel = strField(rc, "label")
	}
	title := strings.TrimSpace(strField(m, "title"))
	if title == "" {
		title = firstNonEmptyLine(strField(m, "prompt"))
	}
	if title == "" {
		title = "Subagent"
	}
	prov := strField(m, "driver")
	if prov == "" || prov == "remote" || prov == "acpRegistry" {
		prov = strField(m, "providerInstanceId")
	}
	id := strField(m, "subagentId")
	if id == "" {
		id = strField(m, "id")
	}
	status := strField(m, "status")
	if status == "idle" && boolField(m, "parked") {
		status = "waiting"
	}
	return Subagent{
		ID:               id,
		ChildThreadID:    childID,
		ChildServerID:    childServer,
		ChildServerLabel: childServerLabel,
		Title:            title,
		Provider:         prov,
		Status:           status,
		Progress:         strField(m, "progress"),
		Result:           strField(m, "result"),
		StartedAt:        strField(m, "startedAt"),
		CompletedAt:      strField(m, "completedAt"),
		RunID:            strField(m, "runId"),
		AppOwned:         strField(m, "origin") == "app_owned",
	}
}

func ParseAttachments(raw any) []Attachment {
	list, ok := raw.([]any)
	if !ok {
		return nil
	}
	var out []Attachment
	for _, elem := range list {
		am, ok := elem.(map[string]any)
		if !ok {
			continue
		}
		typ := strField(am, "type")
		if typ != "image" && typ != "file" {
			continue
		}
		out = append(out, Attachment{
			ID:        strField(am, "id"),
			Name:      strField(am, "name"),
			MimeType:  strField(am, "mimeType"),
			SizeBytes: u64Field(am, "sizeBytes"),
			IsImage:   typ == "image",
		})
	}
	return out
}

// ParseHtmlRender extracts an html_render descriptor recursively from dynamic_tool output.
func ParseHtmlRender(v any, depth int) *HtmlRender {
	if depth > 5 || v == nil {
		return nil
	}
	switch x := v.(type) {
	case string:
		t := strings.TrimSpace(x)
		if !strings.HasPrefix(t, "{") {
			return nil
		}
		var parsed any
		if err := json.Unmarshal([]byte(t), &parsed); err != nil {
			return nil
		}
		return ParseHtmlRender(parsed, depth+1)
	case []any:
		for _, item := range x {
			if im, ok := item.(map[string]any); ok {
				if txt, ok := im["text"]; ok {
					if hr := ParseHtmlRender(txt, depth+1); hr != nil {
						return hr
					}
				}
			}
		}
		return nil
	case map[string]any:
		if boolField(x, "isError") || boolField(x, "is_error") {
			return nil
		}
		if hrMap := mapField(x, "htmlRender"); hrMap != nil {
			attID := strings.TrimSpace(strField(hrMap, "attachmentId"))
			if attID == "" || len(attID) > 256 {
				return nil
			}
			title := strings.TrimSpace(strField(hrMap, "title"))
			if title == "" {
				title = "HTML"
			}
			height := intField(hrMap, "height")
			if height <= 0 || height > 100000 {
				height = 320
			}
			var heights []HtmlHeight
			if rawH := sliceField(hrMap, "heights"); len(rawH) > 0 && len(rawH) <= 24 {
				valid := true
				for _, pair := range rawH {
					arr, ok := pair.([]any)
					if !ok || len(arr) < 2 {
						valid = false
						break
					}
					w, ok1 := arr[0].(float64)
					h, ok2 := arr[1].(float64)
					if !ok1 || !ok2 || w <= 0 || w > 10000 || h <= 0 {
						valid = false
						break
					}
					heights = append(heights, HtmlHeight{Width: int(w), Height: int(h)})
				}
				if valid {
					sort.Slice(heights, func(i, j int) bool { return heights[i].Width < heights[j].Width })
				} else {
					heights = nil
				}
			}
			return &HtmlRender{
				AttachmentID: attID,
				Title:        title,
				Height:       height,
				Heights:      heights,
			}
		}
		if sc, ok := x["structuredContent"]; ok {
			if hr := ParseHtmlRender(sc, depth+1); hr != nil {
				return hr
			}
		}
		if c, ok := x["content"]; ok {
			if hr := ParseHtmlRender(c, depth+1); hr != nil {
				return hr
			}
		}
	}
	return nil
}

func extractOutputText(v any) string {
	out := fullOutputText(v)
	if len(out) > 20000 {
		return out[:20000] + "\n…"
	}
	return out
}

func fullOutputText(v any) string {
	if v == nil {
		return ""
	}
	var out string
	switch x := v.(type) {
	case string:
		out = x
	case []any:
		var parts []string
		for _, elem := range x {
			if em, ok := elem.(map[string]any); ok {
				if t := strField(em, "text"); t != "" {
					parts = append(parts, t)
				}
			}
		}
		out = strings.Join(parts, "\n")
	case map[string]any:
		for _, k := range []string{"content", "stdout", "text"} {
			if sub, ok := x[k]; ok {
				if s := fullOutputText(sub); s != "" {
					out = s
					break
				}
			}
		}
		if out == "" {
			if b, err := json.Marshal(x); err == nil {
				out = string(b)
			}
		}
	default:
		if b, err := json.Marshal(x); err == nil {
			out = string(b)
		}
	}
	return out
}

func ParseTurnItem(m map[string]any) (TurnItem, bool) {
	status := strField(m, "status")
	it := TurnItem{
		ID:          strField(m, "id"),
		Ordinal:     u64Field(m, "ordinal"),
		RunID:       strField(m, "runId"),
		MessageID:   strField(m, "messageId"),
		Text:        strField(m, "text"),
		Active:      status == "running" || status == "waiting" || status == "pending",
		Failed:      status == "failed",
		RequestID:   strField(m, "requestId"),
		StartedAt:   strField(m, "startedAt"),
		CompletedAt: strField(m, "completedAt"),
		Attachments: ParseAttachments(m["attachments"]),
	}

	readOutput := func() {
		if boolField(m, "outputExpired") {
			it.OutputState = "expired"
		} else if boolField(m, "outputOmitted") {
			it.OutputState = "omitted"
		} else if out, ok := m["output"]; ok && out != nil {
			it.OutputState = "full"
			it.Output = extractOutputText(out)
		} else {
			it.OutputState = "none"
		}
	}

	switch typ := strField(m, "type"); typ {
	case "user_message":
		it.Kind = ItemUser
		intent := strField(m, "inputIntent")
		it.IsSteer = intent == "steer" || intent == "promoted_queued_to_steer"
		it.PendingSteer = it.IsSteer && status == "pending"
	case "assistant_message":
		it.Kind = ItemAssistant
	case "reasoning":
		it.Kind = ItemReasoning
	case "checkpoint", "run_interrupt_request":
		return it, false
	case "run_interrupt_result", "system_notice":
		it.Kind = ItemNotice
		it.Text = strField(m, "message")
	case "proposed_plan":
		it.Kind = ItemPlan
		it.Text = strField(m, "markdown")
	case "subagent":
		s := ParseSubagent(m)
		it.Kind = ItemSubagent
		it.Active = s.Status == "pending" || s.Status == "running" || s.Status == "waiting"
		if it.Active {
			it.Detail = s.Progress
		} else {
			it.Detail = s.Status
		}
		it.Text = s.Title
		it.Output = s.Result
		it.Provider = s.Provider
		it.ChildThreadID = s.ChildThreadID
		it.ChildServerID = s.ChildServerID
		it.ChildServerLabel = s.ChildServerLabel
	case "notification":
		it.Kind = ItemNotice
		it.Text = strField(m, "summary")
		it.Detail = strField(m, "outcome")
		it.Output = strField(m, "detail")
		if src := mapField(m, "source"); src != nil {
			k := strField(src, "kind")
			if k == "delegated_task" || k == "subagent" || strField(src, "work") == "subagent" {
				it.Kind = ItemSubagentNotice
			}
			it.ChildThreadID = strField(src, "childThreadId")
		}
	case "dynamic_tool":
		it.Kind = ItemTool
		it.ToolName = strField(m, "toolName")
		it.Text = strField(m, "title")
		if it.Text == "" {
			it.Text = it.ToolName
		}
		if strings.HasSuffix(it.ToolName, "html_render") && status == "completed" {
			if hr := ParseHtmlRender(m["output"], 0); hr != nil {
				it.Kind = ItemHtml
				it.Text = hr.Title
				it.Html = hr
				return it, true
			}
		}
		readOutput()
	case "command_execution":
		it.Kind = ItemCommand
		switch status {
		case "waiting", "pending":
			it.Text = "Run"
		case "running":
			it.Text = "Running"
		default:
			it.Text = "Ran"
		}
		it.Detail = firstNonEmptyLine(strField(m, "input"))
		readOutput()
	case "file_change":
		it.Kind = ItemFileChange
		it.Text = "Changed"
		it.Detail = strField(m, "fileName")
		for _, raw := range sliceField(m, "changes") {
			if cm, ok := raw.(map[string]any); ok {
				if p := strField(cm, "path"); p != "" {
					it.FilePaths = append(it.FilePaths, p)
				}
			}
		}
		if len(it.FilePaths) == 0 && it.Detail != "" {
			it.FilePaths = append(it.FilePaths, it.Detail)
		}
	case "approval_request":
		it.Kind = ItemApproval
		it.Text = strField(m, "prompt")
		for _, raw := range sliceField(m, "options") {
			if om, ok := raw.(map[string]any); ok {
				val := strField(om, "decision")
				if val == "" {
					val = strField(om, "value")
				}
				it.Options = append(it.Options, RuntimeOption{
					Value:       val,
					Label:       strField(om, "label"),
					Description: strField(om, "description"),
				})
			}
		}
		if len(it.Options) == 0 {
			it.Options = []RuntimeOption{
				{Value: "accept", Label: "Approve"},
				{Value: "acceptForSession", Label: "Always allow this session"},
				{Value: "decline", Label: "Decline"},
				{Value: "cancel", Label: "Cancel"},
			}
		}
	case "user_input_request":
		it.Kind = ItemQuestion
		for _, raw := range sliceField(m, "questions") {
			if qm, ok := raw.(map[string]any); ok {
				q := RuntimeQuestion{
					ID:          strField(qm, "id"),
					Header:      strField(qm, "header"),
					Question:    strField(qm, "question"),
					MultiSelect: boolField(qm, "multiSelect"),
					AllowCustom: true,
				}
				if ac, ok := qm["allowCustomAnswer"].(bool); ok {
					q.AllowCustom = ac
				}
				for _, optRaw := range sliceField(qm, "options") {
					if om, ok := optRaw.(map[string]any); ok {
						val := strField(om, "value")
						lbl := strField(om, "label")
						if val == "" {
							val = lbl
						}
						q.Options = append(q.Options, RuntimeOption{
							Value:       val,
							Label:       lbl,
							Description: strField(om, "description"),
						})
					}
				}
				it.Questions = append(it.Questions, q)
			}
		}
	case "error":
		it.Kind = ItemError
		if f := mapField(m, "failure"); f != nil {
			it.Text = strField(f, "message")
		}
	default:
		it.Kind = ItemTool
		it.Text = strField(m, "title")
		if it.Text == "" {
			it.Text = strings.ReplaceAll(typ, "_", " ")
		}
		readOutput()
	}
	return it, true
}

func ParseServerConfig(serverID string, m map[string]any) ServerConfig {
	cfg := ServerConfig{
		ServerID:    serverID,
		ScratchRoot: strField(m, "scratchWorkspaceRoot"),
	}
	if env := mapField(m, "environment"); env != nil {
		cfg.Label = strField(env, "label")
		cfg.Version = strField(env, "serverVersion")
		if caps := mapField(env, "capabilities"); caps != nil {
			if fa := mapField(caps, "fileAttachments"); fa != nil {
				cfg.MaxUploadBytes = u64Field(fa, "maxUploadBytes")
				cfg.SupportsUpload = cfg.MaxUploadBytes > 0
			}
		}
	}
	settings := configSettings(m)
	instances := mapField(settings, "providerInstances")
	cfg.Providers = []Provider{}
	profiles := mapField(m, "modelCapabilityProfiles")
	for _, raw := range sliceField(m, "providers") {
		pm, ok := raw.(map[string]any)
		if !ok {
			continue
		}
		instance := mapField(instances, strField(pm, "instanceId"))
		if instance == nil {
			instance = pm
		}
		if !allowedProvider(strField(pm, "driver"), instance) {
			continue
		}
		prov := Provider{
			Config:      mapField(instance, "config"),
			AuthStatus:  strField(pm, "authStatus"),
			InstanceID:  strField(pm, "instanceId"),
			Driver:      strField(pm, "driver"),
			DisplayName: strField(pm, "displayName"),
			Enabled:     boolField(pm, "enabled"),
			Available:   strField(pm, "availability") != "unavailable",
			Status:      strField(pm, "status"),
		}
		switch strings.ToLower(prov.Status) {
		case "missing", "uninstalled", "not_installed":
			prov.Installed = false
		default:
			prov.Installed = pm["installed"] != false
		}
		for _, raw := range sliceField(instance, "environment") {
			if entry, ok := raw.(map[string]any); ok {
				prov.Environment = append(prov.Environment, entry)
			}
		}
		if prov.DisplayName == "" {
			prov.DisplayName = prov.Driver
		}
		if auth := mapField(pm, "auth"); auth != nil {
			prov.AuthStatus = cmp.Or(strField(auth, "status"), prov.AuthStatus)
			prov.Email = strField(auth, "email")
		}
		for _, rm := range sliceField(pm, "supportedRuntimeModes") {
			if s, ok := rm.(string); ok {
				prov.SupportedRuntimeModes = append(prov.SupportedRuntimeModes, s)
			}
		}
		for _, mmRaw := range sliceField(pm, "models") {
			mm, ok := mmRaw.(map[string]any)
			if !ok {
				continue
			}
			slug := strField(mm, "slug")
			name := strField(mm, "name")
			if name == "" {
				name = slug
			}
			model := ProviderModel{
				Slug:      slug,
				Name:      name,
				ShortName: strField(mm, "shortName"),
				SubGroup:  strField(mm, "subProvider"),
				IsDefault: boolField(mm, "isDefault"),
				IsLegacy:  boolField(mm, "isLegacy"),
			}
			if caps := mapField(mm, "capabilities"); caps != nil {
				var optList []any
				if profID := strField(caps, "optionProfileId"); profID != "" && profiles != nil {
					optList = sliceField(profiles, profID)
				} else {
					optList = sliceField(caps, "optionDescriptors")
				}
				for _, optRaw := range optList {
					om, ok := optRaw.(map[string]any)
					if !ok {
						continue
					}
					typ := strField(om, "type")
					if typ != "select" && typ != "boolean" {
						continue
					}
					desc := ModelOptionDescriptor{
						ID:        strField(om, "id"),
						Label:     strField(om, "label"),
						Role:      strField(om, "role"),
						IsBoolean: typ == "boolean",
					}
					for _, choiceRaw := range sliceField(om, "options") {
						if cm, ok := choiceRaw.(map[string]any); ok {
							cid := strField(cm, "id")
							clbl := strField(cm, "label")
							if clbl == "" {
								clbl = cid
							}
							desc.Values = append(desc.Values, cid)
							desc.Labels = append(desc.Labels, clbl)
							if desc.DefaultVal == nil && boolField(cm, "isDefault") {
								desc.DefaultVal = cid
							}
						}
					}
					if cv := om["currentValue"]; cv != nil {
						desc.DefaultVal = cv
					}
					model.Options = append(model.Options, desc)
				}
			}
			prov.Models = append(prov.Models, model)
		}
		cfg.Providers = append(cfg.Providers, prov)
	}
	if settings != nil {
		if model := ParseModelSelection(mapField(settings, "defaultModelSelection")); model != nil {
			for _, p := range cfg.Providers {
				if p.InstanceID == model.InstanceID {
					cfg.DefaultModel = model
					break
				}
			}
		}
		cfg.DefaultMode = strField(settings, "defaultRuntimeMode")
	}
	return cfg
}

func configSettings(m map[string]any) map[string]any {
	settings := mapField(m, "settings")
	if settings == nil {
		if sparse := mapField(m, "sparseSettings"); sparse != nil {
			if inner := mapField(sparse, "settings"); inner != nil {
				settings = inner
			} else {
				settings = sparse
			}
		}
	}
	return settings
}

// NewerRelease compares GitHub release tags using SemVer precedence. Build
// metadata does not affect ordering, and numeric identifiers can be arbitrarily long.
func NewerRelease(current, latest string) (bool, error) {
	parse := func(tag string) ([]string, error) {
		m := releaseVersion.FindStringSubmatch(tag)
		if m == nil {
			return nil, fmt.Errorf("invalid semantic version %q", tag)
		}
		parts := m[1:4:4]
		if m[4] != "" {
			for id := range strings.SplitSeq(m[4], ".") {
				if numericID(id) && len(id) > 1 && id[0] == '0' {
					return nil, fmt.Errorf("invalid semantic version %q", tag)
				}
				parts = append(parts, id)
			}
		}
		return parts, nil
	}
	a, err := parse(current)
	if err != nil {
		return false, err
	}
	b, err := parse(latest)
	if err != nil {
		return false, err
	}
	for i := range min(len(a), len(b)) {
		x, y := a[i], b[i]
		if x == y {
			continue
		}
		nx, ny := numericID(x), numericID(y)
		if nx != ny {
			return nx, nil
		}
		if nx && len(x) != len(y) {
			return len(y) > len(x), nil
		}
		return y > x, nil
	}
	if len(a) == 3 || len(b) == 3 {
		return len(b) < len(a), nil
	}
	return len(b) > len(a), nil
}

var releaseVersion = regexp.MustCompile(`^v?(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(?:-([a-zA-Z0-9-]+(?:\.[a-zA-Z0-9-]+)*))?(?:\+[a-zA-Z0-9-]+(?:\.[a-zA-Z0-9-]+)*)?$`)

func numericID(s string) bool {
	return strings.Trim(s, "0123456789") == ""
}
