package ui

import (
	"context"
	"encoding/json"
	"github.com/go-musicfox/go-musicfox/internal/playlist"
	"github.com/go-musicfox/go-musicfox/internal/structs"
	"net"
	"testing"
	"time"
)

func TestUDPPage(t *testing.T) {
	p := &Player{}
	songs := []structs.Song{{Id: 1}, {Id: 2}, {Id: 3}, {Id: 4}, {Id: 5}, {Id: 6}, {Id: 7}}
	a := p.queuePage(UdpCommand{Source: 1, Offset: 0}, songs)
	b := p.queuePage(UdpCommand{Source: 1, Offset: 5}, songs)
	if len(a.Items) != 5 || !a.More || b.More || len(b.Items) != 2 || b.Items[0].ID != 6 || a.Version != b.Version {
		t.Fatal("pagination", a, b)
	}
	songs[6].Id = 99
	if p.queuePage(UdpCommand{Source: 1, Offset: 0}, songs).Version == a.Version {
		t.Fatal("stale version")
	}
}

func TestUDPQueueLoopback(t *testing.T) {
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	addr := &net.UDPAddr{IP: net.IPv4(127, 0, 0, 1)}
	server, err := net.ListenUDP("udp4", addr)
	if err != nil {
		t.Fatal(err)
	}
	p := &Player{playlistManager: playlist.NewPlaylistManager()}
	songs := make([]structs.Song, 13)
	for i := range songs {
		songs[i].Id = int64(i + 1)
	}
	p.InitSongManager(7, songs)
	go listenCommands(ctx, p, server)
	client, err := net.DialUDP("udp4", nil, server.LocalAddr().(*net.UDPAddr))
	if err != nil {
		t.Fatal(err)
	}
	defer client.Close()
	client.SetDeadline(time.Now().Add(2 * time.Second))
	for _, off := range []int{-1, 10, 0} {
		data, _ := json.Marshal(map[string]any{"command": "browse", "offset": off, "source": 0})
		if _, err := client.Write(data); err != nil {
			t.Fatal(err)
		}
		buf := make([]byte, 4096)
		n, err := client.Read(buf)
		if err != nil {
			t.Fatal(err)
		}
		var page listPage
		if err := json.Unmarshal(buf[:n], &page); err != nil {
			t.Fatal(err)
		}
		if off == -1 {
			off = 5
		}
		if page.Current != 7 || page.Offset != off || len(page.Items) != min(5, 13-off) || page.Items[0].ID != int64(off+1) || page.More != (off < 10) {
			t.Fatal(page)
		}
	}
}
