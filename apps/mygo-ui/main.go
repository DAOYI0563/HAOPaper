package main

import (
	"context"
	"encoding/json"
	"flag"
	"fmt"
	"log"
	"strings"

	"github.com/egoist/mygo"
	"github.com/egoist/mygo/ui"
)

type project struct {
	ID       string `json:"id"`
	Title    string `json:"title"`
	Brief    string `json:"brief"`
	Revision int    `json:"revision"`
	Archived bool   `json:"archived"`
}

type researchRun struct {
	Stage  string  `json:"stage"`
	Status string  `json:"status"`
	Reason *string `json:"reason"`
}

type workspace struct {
	Projects []project `json:"projects"`
}
type message struct {
	Role    string `json:"role"`
	Content string `json:"content"`
}
type snapshot struct {
	Project      project        `json:"project"`
	Run          researchRun    `json:"run"`
	Messages     []message      `json:"messages"`
	RecordCounts map[string]int `json:"record_counts"`
}

type backend interface {
	call(context.Context, string, any, any) error
	callWithID(context.Context, string, string, any, any) error
}

type app struct {
	win               *mygo.Window
	backend           backend
	page              string
	selected          string
	workspace         workspace
	project           *snapshot
	loading           bool
	errorText         string
	noticeText        string
	controlBusy       bool
	chatDraft         string
	chatBusy          bool
	chatOpen          bool
	chatRequestID     string
	chatProjectID     string
	createTitle       string
	createBrief       string
	createID          string
	createBusy        bool
	createAttempted   bool
	stream            string
	refreshGeneration int
}

func (a *app) createProject() {
	if a.backend == nil || a.createBusy || strings.TrimSpace(a.createTitle) == "" || strings.TrimSpace(a.createBrief) == "" {
		return
	}
	if a.createID == "" {
		id, err := newRequestID()
		if err != nil {
			a.errorText = "无法生成请求标识：" + err.Error()
			return
		}
		a.createID = id
	}
	title, brief, id := a.createTitle, a.createBrief, a.createID
	a.createBusy, a.createAttempted = true, true
	go func() {
		var created project
		err := a.backend.callWithID(context.Background(), id, "create_project", map[string]any{"title": title, "brief": brief}, &created)
		a.update(func() {
			a.createBusy = false
			if err != nil {
				a.errorText = err.Error()
				return
			}
			a.createTitle, a.createBrief, a.createID = "", "", ""
			a.createAttempted = false
			a.selected, a.page, a.project, a.stream = created.ID, "overview", nil, ""
			a.refresh()
		})
	}()
}

func (a *app) update(fn func()) {
	if a.win != nil {
		a.win.Update(fn)
	} else {
		fn()
	}
}

func (a *app) refresh() {
	if a.backend == nil {
		return
	}
	a.refreshGeneration++
	generation, selected := a.refreshGeneration, a.selected
	a.loading = true
	go func() {
		var ws workspace
		err := a.backend.call(context.Background(), "workspace", nil, &ws)
		if err == nil && selected == "" {
			for _, p := range ws.Projects {
				if !p.Archived {
					selected = p.ID
					break
				}
			}
		}
		var detail *snapshot
		if err == nil && selected != "" {
			detail = &snapshot{}
			err = a.backend.call(context.Background(), "project", map[string]any{"project_id": selected}, detail)
		}
		a.update(func() {
			if generation != a.refreshGeneration {
				return
			}
			a.loading = false
			if err != nil {
				a.errorText = err.Error()
				return
			}
			a.errorText = ""
			a.workspace, a.selected, a.project = ws, selected, detail
		})
	}()
}

func (a *app) onEvent(raw json.RawMessage) {
	var event struct{ Type, ProjectID, TaskKind, Text string }
	var value map[string]json.RawMessage
	if json.Unmarshal(raw, &value) != nil {
		return
	}
	_ = json.Unmarshal(value["type"], &event.Type)
	_ = json.Unmarshal(value["project_id"], &event.ProjectID)
	_ = json.Unmarshal(value["task_kind"], &event.TaskKind)
	_ = json.Unmarshal(value["text"], &event.Text)
	a.update(func() {
		if event.Type == "model_delta" && event.ProjectID == a.selected && event.TaskKind == "chat" {
			a.stream += event.Text
		} else if event.Type == "state_changed" || event.Type == "task_finished" {
			if event.Type == "task_finished" && event.ProjectID == a.selected && event.TaskKind == "chat" {
				a.stream = ""
			}
			a.refresh()
		}
	})
}

func (a *app) sendChat() {
	if a.backend == nil || a.selected == "" || a.chatBusy || strings.TrimSpace(a.chatDraft) == "" {
		return
	}
	if a.chatRequestID == "" {
		id, err := newRequestID()
		if err != nil {
			a.errorText = "无法生成请求标识：" + err.Error()
			return
		}
		a.chatRequestID, a.chatProjectID = id, a.selected
	}
	text, projectID, requestID := strings.TrimSpace(a.chatDraft), a.chatProjectID, a.chatRequestID
	a.chatBusy = true
	go func() {
		err := a.backend.callWithID(context.Background(), requestID, "send_message", map[string]any{
			"project_id": projectID, "content": text, "stage": nil, "attachments": []any{},
		}, nil)
		a.update(func() {
			a.chatBusy = false
			if err != nil {
				a.errorText = err.Error()
				return
			}
			if strings.TrimSpace(a.chatDraft) == text {
				a.chatDraft = ""
			}
			a.chatRequestID, a.chatProjectID = "", ""
			a.refresh()
		})
	}()
}

func (a *app) control(action string) {
	if a.backend == nil || a.selected == "" || a.controlBusy {
		return
	}
	id := a.selected
	a.controlBusy = true
	go func() {
		var receipt struct {
			Message string `json:"message"`
		}
		err := a.backend.call(context.Background(), "control_run", map[string]any{"project_id": id, "action": action}, &receipt)
		a.update(func() {
			a.controlBusy = false
			if err != nil {
				a.errorText = err.Error()
				return
			}
			a.noticeText = receipt.Message
			a.refresh()
		})
	}()
}

var stageLabels = map[string]string{
	"PROJECT_INTAKE": "研究理解", "PAPER_INGESTION": "论文解析", "EVIDENCE_MAPPING": "证据整理",
	"RESEARCH_LANDSCAPE": "领域地图", "PROBLEM_DISCOVERY": "问题发现", "IDEA_GENERATION": "候选探索",
	"LITERATURE_VERIFICATION": "文献核查", "NOVELTY_REVIEW": "创新审查", "MODEL_DEBATE": "多模型辩论",
	"IDEA_SELECTION": "主选题", "THEORY_FORMULATION": "理论构建", "THEORY_VERIFICATION": "理论复核",
	"EXPERIMENT_DESIGN": "实验设计", "SIMULATION_DESIGN": "仿真设计", "SIMULATION_IMPLEMENTATION": "代码与基线",
	"SIMULATION_EXECUTION": "仿真运行", "SIMULATION_REVIEW": "结果复核", "RESEARCH_ITERATION": "科研迭代",
	"HARDWARE_MAPPING": "设备映射", "HARDWARE_PLAN": "硬件方案", "HARDWARE_DRY_RUN": "硬件模拟",
	"HARDWARE_EXECUTION": "硬件执行", "HARDWARE_REVIEW": "实测复核", "FINAL_VALIDATION": "最终复核",
	"RESEARCH_PACKAGE": "科研资料", "CLOSED": "已收尾",
}
var statusLabels = map[string]string{"QUEUED": "排队中", "RUNNING": "运行中", "PAUSED": "已暂停", "BLOCKED": "待处理", "FAILED": "执行失败", "CANCEL_REQUESTED": "正在取消", "CANCELLED": "已取消", "CLOSED": "已收尾"}

func label(labels map[string]string, key string) string {
	if value := labels[key]; value != "" {
		return value
	}
	return key
}

func (a *app) view(c *ui.Context) {
	t := c.Theme()
	width, _ := c.Size()
	compact := width < 1020
	ui.Column(c).Fill().Background(t.Background).Children(func() {
		ui.Row(c).Height(54).Padding(12, 18).AlignItems(ui.Center).Background(ui.Hex("#16202a")).Children(func() {
			ui.Text(c, "HAOPaper").Bold().FontSize(17).TextColor(ui.Hex("#eaf0f1"))
			ui.Text(c, "  ·  MyGO 开发预览").TextColor(ui.Hex("#9fb1bb"))
			if compact && a.project != nil {
				ui.Spacer(c)
				name := "研究助手"
				if a.chatOpen {
					name = "返回研究内容"
				}
				if ui.Button(c, name).Clicked() {
					a.chatOpen = !a.chatOpen
				}
			}
		})
		ui.Row(c).Grow(1).AlignItems(ui.Stretch).Children(func() {
			sidebarWidth := float32(210)
			if compact {
				sidebarWidth = 150
			}
			if ui.Sidebar(c, &a.page, func() {
				ui.SidebarSection(c, "研究工作区", nil, func() {
					ui.SidebarItem(c, "overview", nil, "研究总览")
					ui.SidebarItem(c, "projects", nil, "项目管理")
				})
			}).Width(sidebarWidth).Changed() {
				a.chatOpen = false
			}
			if !compact || !a.chatOpen {
				ui.Column(c).Grow(1).AlignItems(ui.Stretch).Children(func() {
					ui.Scroll(c).Grow(1).Padding(24, 30).Gap(16).Children(func() {
						if a.errorText != "" {
							ui.Text(c, a.errorText).TextColor(ui.Hex("#b1303f"))
						}
						if a.noticeText != "" {
							ui.Text(c, a.noticeText).TextColor(t.TextMuted)
						}
						if a.loading {
							ui.Text(c, "正在读取本地工作区…").TextColor(t.TextMuted)
						}
						if a.page == "projects" {
							a.projects(c)
						} else if a.page == "create" {
							a.createForm(c)
						} else {
							a.overview(c)
						}
					})
				})
			}
			if a.project != nil && (!compact || a.chatOpen) {
				a.chat(c, compact)
			}
		})
		ui.Row(c).Height(28).Padding(4, 18).Background(ui.Hex("#16202a")).Children(func() {
			ui.Text(c, "本地工作区  ·  自动保存").FontSize(11).TextColor(ui.Hex("#9fb1bb"))
		})
	})
}

func (a *app) overview(c *ui.Context) {
	t := c.Theme()
	ui.Text(c, "研究总览").Bold().FontSize(25)
	if a.project == nil {
		ui.Text(c, "从一个问题开始，逐步建立可追溯的研究证据。").TextColor(t.TextMuted)
		ui.Text(c, "选择已有项目，或创建一个新项目。当前原生界面仅供迁移验证。")
		if ui.PrimaryButton(c, "创建项目").Clicked() {
			a.page = "create"
		}
		return
	}
	p := a.project
	ui.Text(c, fmt.Sprintf("%s · %s · 第 %d 次修订", label(stageLabels, p.Run.Stage), label(statusLabels, p.Run.Status), p.Project.Revision)).TextColor(t.TextMuted)
	if p.Run.Status == "RUNNING" || p.Run.Status == "QUEUED" {
		if ui.Button(c, "暂停研究").Disabled(a.controlBusy).Clicked() {
			a.control("pause")
		}
	} else if p.Run.Status != "CLOSED" && p.Run.Status != "CANCELLED" && p.Run.Status != "CANCEL_REQUESTED" {
		if ui.PrimaryButton(c, "继续研究").Disabled(a.controlBusy).Clicked() {
			a.control("resume")
		}
	}
	ui.Column(c).Padding(18).Gap(10).Background(t.Surface).Border(1, t.Border).Children(func() {
		ui.Text(c, p.Project.Title).Bold().FontSize(19)
		ui.Text(c, p.Project.Brief).Selectable()
		ui.Text(c, fmt.Sprintf("论文材料 %d  ·  研究证据 %d", p.RecordCounts["source_paper"], p.RecordCounts["evidence_claim"])).TextColor(t.TextMuted)
		if p.Run.Reason != nil && *p.Run.Reason != "" {
			ui.Text(c, *p.Run.Reason)
		}
	})
}

func (a *app) projects(c *ui.Context) {
	t := c.Theme()
	ui.Text(c, "项目管理").Bold().FontSize(25)
	if ui.PrimaryButton(c, "新建项目").Disabled(a.chatRequestID != "").Clicked() {
		a.page = "create"
	}
	if len(a.workspace.Projects) == 0 {
		ui.Text(c, "当前工作区没有项目。").TextColor(t.TextMuted)
	}
	for _, p := range a.workspace.Projects {
		p := p
		ui.Column(c.Key(p.ID)).Padding(16).Gap(8).Background(t.Surface).Border(1, t.Border).Children(func() {
			ui.Text(c, p.Title).Bold().FontSize(16)
			ui.Text(c, p.Brief).TextColor(t.TextMuted)
			if ui.Button(c, "打开项目").Label("打开项目：" + p.Title).Disabled(a.chatRequestID != "").Clicked() {
				a.selected, a.page, a.project, a.stream = p.ID, "overview", nil, ""
				a.refresh()
			}
		})
	}
}

func (a *app) createForm(c *ui.Context) {
	ui.Text(c, "新建科研项目").Bold().FontSize(25)
	ui.Text(c, "保留你的原始想法，研究过程将结合论文逐步细化。")
	ui.Text(c, "项目名称")
	ui.TextInput(c, &a.createTitle).Label("项目名称").Placeholder("例如：复杂环境下的稳健估计").MaxLength(160).Disabled(a.createAttempted)
	ui.Text(c, "研究描述")
	ui.TextArea(c, &a.createBrief).Label("研究描述").Placeholder("我想研究…目前遇到的问题是…").Height(160).Disabled(a.createAttempted)
	if a.createAttempted && !a.createBusy {
		ui.Text(c, "请求未确认。可以重试同一请求，系统会避免重复创建。")
	}
	ui.Row(c).Gap(8).Children(func() {
		button := "创建项目"
		if a.createAttempted {
			button = "重试创建"
		}
		if ui.PrimaryButton(c, button).Disabled(a.createBusy || strings.TrimSpace(a.createTitle) == "" || strings.TrimSpace(a.createBrief) == "").Clicked() {
			a.createProject()
		}
		if ui.Button(c, "返回项目列表").Disabled(a.createBusy).Clicked() {
			a.page = "projects"
		}
	})
}

func (a *app) chat(c *ui.Context, compact bool) {
	t := c.Theme()
	panel := ui.Column(c)
	if compact {
		panel.Grow(1)
	} else {
		panel.Width(320)
	}
	panel.BorderWidth(0, 0, 0, 1).BorderColor(t.Border).Children(func() {
		ui.Text(c, "研究助手").Bold().Padding(16)
		ui.Scroll(c).Grow(1).Padding(16).Gap(12).Children(func() {
			for _, m := range a.project.Messages {
				ui.Column(c).Gap(4).Children(func() {
					ui.Text(c, m.Role).FontSize(11).TextColor(t.TextMuted)
					ui.Text(c, m.Content).Selectable()
				})
			}
			if a.stream != "" {
				ui.Text(c, a.stream).Selectable()
			}
		})
		ui.Column(c).Padding(12).Gap(8).Children(func() {
			ui.TextArea(c, &a.chatDraft).Label("研究助手消息").Placeholder("提出问题或补充研究条件").Height(90).Disabled(a.chatRequestID != "")
			button := "发送"
			if a.chatRequestID != "" && !a.chatBusy {
				button = "重试发送"
				ui.Text(c, "发送状态未确认。重试使用同一请求；放弃后请先核对对话记录。").TextColor(t.TextMuted)
				if ui.Button(c, "放弃本次重试").Clicked() {
					a.chatRequestID, a.chatProjectID = "", ""
				}
			}
			if ui.PrimaryButton(c, button).Disabled(a.chatBusy || strings.TrimSpace(a.chatDraft) == "").Clicked() {
				a.sendChat()
			}
		})
	})
}

func main() {
	engine := flag.String("engine", "", "科研引擎可执行文件")
	data := flag.String("data-dir", "", "独立测试工作区")
	credentials := flag.String("credentials-dir", "", "测试凭据目录")
	resources := flag.String("resource-dir", "", "配套资源目录")
	flag.Parse()
	if *engine == "" || *data == "" || *credentials == "" || *resources == "" {
		log.Fatal("开发预览必须显式指定 --engine、--data-dir、--credentials-dir 和 --resource-dir")
	}
	a := &app{page: "overview"}
	events := make(chan json.RawMessage, 256)
	client, err := startEngine(*engine, *data, *credentials, *resources, func(event json.RawMessage) { events <- event })
	if err != nil {
		log.Fatal(err)
	}
	defer client.close()
	a.backend = client
	mygo.App.WhenReady(func() {
		a.win = mygo.NewWindow(mygo.WindowOptions{Title: "HAOPaper · MyGO 开发预览", Width: 1440, Height: 900, MinWidth: 640, MinHeight: 480, Content: ui.View(a.view)})
		go func() {
			for {
				select {
				case event := <-events:
					a.onEvent(event)
				case <-client.done:
					return
				}
			}
		}()
		a.refresh()
	})
	if err := mygo.App.Run(); err != nil {
		log.Fatal(err)
	}
}
