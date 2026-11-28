package main

import (
	"context"
	"os"
	"path/filepath"
	"sync"
	"testing"
)

func TestEngineConcurrentWorkspaceRequests(t *testing.T) {
	engine := os.Getenv("HAOPAPER_MYGO_ENGINE")
	if engine == "" {
		t.Skip("set HAOPAPER_MYGO_ENGINE to run the sidecar integration test")
	}
	root := t.TempDir()
	client, err := startEngine(engine, root, filepath.Join(root, "credentials"), root, nil)
	if err != nil {
		t.Fatal(err)
	}
	defer client.close()
	var wg sync.WaitGroup
	for i := 0; i < 8; i++ {
		wg.Add(1)
		go func() {
			defer wg.Done()
			var ws workspace
			if err := client.call(context.Background(), "workspace", nil, &ws); err != nil {
				t.Error(err)
			} else if ws.Projects == nil {
				t.Error("workspace did not return a projects array")
			}
		}()
	}
	wg.Wait()
	if err := client.call(context.Background(), "does_not_exist", nil, nil); err == nil {
		t.Fatal("unknown command should return an error")
	}
	var first, second project
	payload := map[string]any{"title": "测试项目", "brief": "独立工作区测试"}
	if err := client.callWithID(context.Background(), "create-once", "create_project", payload, &first); err != nil {
		t.Fatal(err)
	}
	if err := client.callWithID(context.Background(), "create-once", "create_project", payload, &second); err != nil {
		t.Fatal(err)
	}
	if first.ID == "" || first.ID != second.ID {
		t.Fatalf("idempotent create returned %q and %q", first.ID, second.ID)
	}
	var ws workspace
	if err := client.call(context.Background(), "workspace", nil, &ws); err != nil {
		t.Fatal(err)
	}
	if len(ws.Projects) != 1 {
		t.Fatalf("got %d projects, want one", len(ws.Projects))
	}
	message := map[string]any{"project_id": first.ID, "content": "当前进度", "stage": nil, "attachments": []any{}}
	var sent1, sent2 struct {
		ObjectID string `json:"object_id"`
	}
	if err := client.callWithID(context.Background(), "message-once", "send_message", message, &sent1); err != nil {
		t.Fatal(err)
	}
	if err := client.callWithID(context.Background(), "message-once", "send_message", message, &sent2); err != nil {
		t.Fatal(err)
	}
	if sent1.ObjectID == "" || sent1.ObjectID != sent2.ObjectID {
		t.Fatalf("idempotent message returned %q and %q", sent1.ObjectID, sent2.ObjectID)
	}
}
