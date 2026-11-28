package main

import (
	"testing"

	"github.com/egoist/mygo/ui"
)

func TestNativeOverviewAndProjectNavigation(t *testing.T) {
	a := &app{page: "overview", workspace: workspace{Projects: []project{{ID: "p1", Title: "测试项目", Brief: "测试条件", Revision: 1}}}}
	tt := ui.NewTester(a.view, 1440, 900)
	if !tt.HasText("研究总览") {
		t.Fatalf("missing overview: %q", tt.Texts())
	}
	if err := tt.Click("项目管理"); err != nil {
		t.Fatal(err)
	}
	if !tt.HasText("测试项目") {
		t.Fatalf("missing project: %q", tt.Texts())
	}
	if err := tt.Click("打开项目：测试项目"); err != nil {
		t.Fatal(err)
	}
	if a.selected != "p1" || a.page != "overview" {
		t.Fatalf("selection = %q, page = %q", a.selected, a.page)
	}
}

func TestCreateFormRequiresBothFields(t *testing.T) {
	a := &app{page: "overview"}
	tt := ui.NewTester(a.view, 1440, 900)
	if err := tt.Click("创建项目"); err != nil {
		t.Fatal(err)
	}
	if !tt.HasText("新建科研项目") {
		t.Fatalf("missing create form: %q", tt.Texts())
	}
	button, ok := tt.Access("创建项目")
	if !ok || !button.Disabled {
		t.Fatal("empty form must not be submittable")
	}
	name, ok := tt.AccessByRole(ui.RoleTextField, "项目名称")
	if !ok {
		t.Fatal("missing project name input")
	}
	tt.ClickAt(name.Bounds.X+name.Bounds.W/2, name.Bounds.Y+name.Bounds.H/2)
	tt.Type("实验项目")
	brief, ok := tt.AccessByRole(ui.RoleTextField, "研究描述")
	if !ok {
		t.Fatal("missing research description input")
	}
	tt.ClickAt(brief.Bounds.X+brief.Bounds.W/2, brief.Bounds.Y+brief.Bounds.H/2)
	tt.Type("测试描述")
	button, ok = tt.Access("创建项目")
	if !ok || button.Disabled {
		t.Fatalf("filled form should be submittable: title=%q brief=%q focus=%v", a.createTitle, a.createBrief, tt.Focused("研究描述"))
	}
}

func TestCompactWindowCanSwitchBetweenContentAndChat(t *testing.T) {
	a := &app{page: "overview", project: &snapshot{Project: project{Title: "测试项目", Brief: "测试条件"}}}
	tt := ui.NewTester(a.view, 640, 600)
	if !tt.HasText("测试项目") {
		t.Fatalf("missing content: %q", tt.Texts())
	}
	if err := tt.Click("研究助手"); err != nil {
		t.Fatal(err)
	}
	if _, ok := tt.AccessByRole(ui.RoleTextField, "研究助手消息"); !ok {
		t.Fatal("missing chat input")
	}
	if err := tt.Click("返回研究内容"); err != nil {
		t.Fatal(err)
	}
	if !tt.HasText("测试项目") {
		t.Fatal("content did not return")
	}
}
