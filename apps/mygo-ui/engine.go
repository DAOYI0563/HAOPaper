package main

import (
	"bufio"
	"context"
	"crypto/rand"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"os/exec"
	"sync"
	"time"
)

type engineReply struct {
	ID     string          `json:"id"`
	Ready  bool            `json:"ready"`
	Event  json.RawMessage `json:"event"`
	Result json.RawMessage `json:"result"`
	Error  *struct {
		Code    string `json:"code"`
		Message string `json:"message"`
	} `json:"error"`
}

type engineClient struct {
	cmd     *exec.Cmd
	stdin   io.WriteCloser
	mu      sync.Mutex
	writeMu sync.Mutex
	pending map[string]chan engineReply
	ready   chan struct{}
	done    chan struct{}
	event   func(json.RawMessage)
}

func startEngine(executable, data, credentials, resources string, event func(json.RawMessage)) (*engineClient, error) {
	cmd := exec.Command(executable, "--data-dir", data, "--credentials-dir", credentials, "--resource-dir", resources)
	stdin, err := cmd.StdinPipe()
	if err != nil {
		return nil, err
	}
	stdout, err := cmd.StdoutPipe()
	if err != nil {
		return nil, err
	}
	cmd.Stderr = os.Stderr
	if err = cmd.Start(); err != nil {
		return nil, err
	}
	c := &engineClient{cmd: cmd, stdin: stdin, pending: make(map[string]chan engineReply), ready: make(chan struct{}), done: make(chan struct{}), event: event}
	go c.read(stdout)
	select {
	case <-c.ready:
		return c, nil
	case <-c.done:
		return nil, errors.New("科研引擎未能启动，请检查数据目录是否已被其他 HAOPaper 占用")
	case <-time.After(20 * time.Second):
		_ = cmd.Process.Kill()
		<-c.done
		return nil, errors.New("科研引擎启动超时")
	}
}

func (c *engineClient) read(r io.Reader) {
	defer close(c.done)
	defer c.cmd.Wait()
	scanner := bufio.NewScanner(r)
	scanner.Buffer(make([]byte, 64*1024), 16*1024*1024)
	for scanner.Scan() {
		var reply engineReply
		if err := json.Unmarshal(scanner.Bytes(), &reply); err != nil {
			continue
		}
		if reply.Ready {
			select {
			case <-c.ready:
			default:
				close(c.ready)
			}
		} else if len(reply.Event) > 0 {
			if c.event != nil {
				c.event(reply.Event)
			}
		} else if reply.ID != "" {
			c.mu.Lock()
			ch := c.pending[reply.ID]
			delete(c.pending, reply.ID)
			c.mu.Unlock()
			if ch != nil {
				ch <- reply
			}
		}
	}
}

func (c *engineClient) call(ctx context.Context, command string, payload any, result any) error {
	id, err := newRequestID()
	if err != nil {
		return err
	}
	return c.callWithID(ctx, id, command, payload, result)
}

func newRequestID() (string, error) {
	var idBytes [16]byte
	if _, err := rand.Read(idBytes[:]); err != nil {
		return "", err
	}
	return hex.EncodeToString(idBytes[:]), nil
}

func (c *engineClient) callWithID(ctx context.Context, id, command string, payload any, result any) error {
	if err := ctx.Err(); err != nil {
		return err
	}
	body := map[string]any{"type": command}
	if payload != nil {
		body["payload"] = payload
	}
	line, err := json.Marshal(map[string]any{"id": id, "envelope": map[string]any{"version": 1, "request_id": id, "command": body}})
	if err != nil {
		return err
	}
	reply := make(chan engineReply, 1)
	c.mu.Lock()
	select {
	case <-c.done:
		c.mu.Unlock()
		return errors.New("科研引擎已退出")
	default:
	}
	if _, exists := c.pending[id]; exists {
		c.mu.Unlock()
		return errors.New("同一请求仍在处理中")
	}
	c.pending[id] = reply
	c.mu.Unlock()
	c.writeMu.Lock()
	_, err = c.stdin.Write(append(line, '\n'))
	c.writeMu.Unlock()
	if err != nil {
		c.mu.Lock()
		delete(c.pending, id)
		c.mu.Unlock()
	}
	if err != nil {
		return fmt.Errorf("无法发送请求，操作状态需要核对: %w", err)
	}
	select {
	case response := <-reply:
		if response.Error != nil {
			return errors.New(response.Error.Message)
		}
		if result != nil {
			return json.Unmarshal(response.Result, result)
		}
		return nil
	case <-ctx.Done():
		c.mu.Lock()
		delete(c.pending, id)
		c.mu.Unlock()
		return errors.New("请求等待中断，请先核对操作是否完成")
	case <-c.done:
		c.mu.Lock()
		delete(c.pending, id)
		c.mu.Unlock()
		return errors.New("科研引擎已退出，请先核对操作是否完成")
	}
}

func (c *engineClient) close() {
	c.writeMu.Lock()
	_ = c.stdin.Close()
	c.writeMu.Unlock()
	select {
	case <-c.done:
	case <-time.After(8 * time.Second):
		_ = c.cmd.Process.Kill()
		<-c.done
	}
}
