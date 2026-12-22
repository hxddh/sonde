// The cases of tools/accuracy, as a Go program does them: accuracy NAME PREFIX
package main

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"slices"
	"strings"
	"sync"

	"github.com/aws/aws-sdk-go-v2/aws"
	"github.com/aws/aws-sdk-go-v2/config"
	"github.com/aws/aws-sdk-go-v2/service/s3"
	"github.com/aws/aws-sdk-go-v2/service/s3/types"
	"github.com/aws/smithy-go"
	smithyhttp "github.com/aws/smithy-go/transport/http"
)

var (
	ctx    = context.Background()
	bucket = aws.String("demo")
	c      *s3.Client
	rows   = []int{1, 2, 3, 4}
	large  = bytes.Repeat([]byte("x"), 70<<10)
)

func must[T any](v T, err error) T {
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
	return v
}

func status(err error) int {
	var r *smithyhttp.ResponseError
	if errors.As(err, &r) {
		return r.HTTPStatusCode()
	}
	return 0
}

func text(v any) []byte {
	if b, ok := v.([]byte); ok {
		return b
	}
	return must(json.Marshal(v))
}

func put(key string, v any, with ...func(*s3.PutObjectInput)) (*s3.PutObjectOutput, error) {
	in := &s3.PutObjectInput{Bucket: bucket, Key: &key, Body: bytes.NewReader(text(v))}
	for _, w := range with {
		w(in)
	}
	return c.PutObject(ctx, in)
}

// On what was read: its ETag, or that there was none.
func on(etag *string) func(*s3.PutObjectInput) {
	return func(in *s3.PutObjectInput) {
		if in.IfMatch = etag; etag == nil {
			in.IfNoneMatch = aws.String("*")
		}
	}
}

func get(key string, unless *string) ([]byte, *string, error) {
	r, err := c.GetObject(ctx, &s3.GetObjectInput{Bucket: bucket, Key: &key, IfNoneMatch: unless})
	if err != nil {
		return nil, nil, err
	}
	defer r.Body.Close()
	b, err := io.ReadAll(r.Body)
	return b, r.ETag, err
}

func load(key string, into any) *string {
	b, etag, err := get(key, nil)
	var e smithy.APIError
	if errors.As(err, &e) && e.ErrorCode() == "NoSuchKey" {
		return nil
	}
	must(b, err)
	must(0, json.Unmarshal(b, into))
	return etag
}

func atOnce(n int, f func(int)) {
	var wg sync.WaitGroup
	for i := range n {
		wg.Go(func() { f(i) })
	}
	wg.Wait()
}

func remove(key string) *s3.DeleteObjectInput {
	return &s3.DeleteObjectInput{Bucket: bucket, Key: &key}
}

type row struct {
	N int `json:"n"`
}

var cases = map[string]func(t string){
	"config-read-each-time": func(t string) {
		must(put(t+"conf.json", 1))
		for range 40 {
			_, _, err := get(t+"conf.json", nil)
			must(0, err)
		}
	},
	"config-watched-with-its-etag": func(t string) {
		etag := must(put(t+"conf.json", 1)).ETag
		for range 40 {
			if _, _, err := get(t+"conf.json", etag); status(err) != 304 {
				must(0, fmt.Errorf("changed: %w", err))
			}
		}
	},
	"a-head-before-every-get": func(t string) {
		key := func(i int) string { return fmt.Sprintf("%sin/%d.json", t, i) }
		atOnce(20, func(i int) { must(put(key(i), row{i})) })
		for i := range 20 {
			must(c.HeadObject(ctx, &s3.HeadObjectInput{Bucket: bucket, Key: aws.String(key(i))}))
			_, _, err := get(key(i), nil)
			must(0, err)
		}
	},
	"sizes-asked-and-a-few-read": func(t string) {
		key := func(i int) string { return fmt.Sprintf("%sin/%d.json", t, i) }
		atOnce(40, func(i int) { must(put(key(i), row{i})) })
		for i := range 40 {
			must(c.HeadObject(ctx, &s3.HeadObjectInput{Bucket: bucket, Key: aws.String(key(i))}))
			if i%10 == 0 {
				_, _, err := get(key(i), nil)
				must(0, err)
			}
		}
	},
	"one-object-a-record": func(t string) {
		for i := range 120 {
			must(put(fmt.Sprintf("%sevents/%d.json", t, i), strings.Repeat("x", 200)))
		}
	},
	"records-in-one-file": func(t string) {
		must(put(t+"events.jsonl", []byte(strings.Repeat(strings.Repeat("x", 200)+"\n", 120))))
	},
	"deletes-one-at-a-time": func(t string) {
		atOnce(40, func(i int) { must(put(fmt.Sprintf("%stmp/%d", t, i), large)) })
		for i := range 40 {
			must(c.DeleteObject(ctx, remove(fmt.Sprintf("%stmp/%d", t, i))))
		}
	},
	"deletes-in-one-request": func(t string) {
		atOnce(40, func(i int) { must(put(fmt.Sprintf("%stmp/%d", t, i), large)) })
		var all []types.ObjectIdentifier
		for i := range 40 {
			all = append(all, types.ObjectIdentifier{Key: aws.String(fmt.Sprintf("%stmp/%d", t, i))})
		}
		must(c.DeleteObjects(ctx, &s3.DeleteObjectsInput{Bucket: bucket, Delete: &types.Delete{Objects: all}}))
	},
	"a-counter-written-back-blind": func(t string) {
		for range 6 {
			v := 0
			load(t+"count.json", &v)
			must(put(t+"count.json", v+1))
		}
	},
	"a-counter-written-back-on-its-etag": func(t string) {
		for range 6 {
			v := 0
			etag := load(t+"count.json", &v)
			must(put(t+"count.json", v+1, on(etag)))
		}
	},
	"job-keeps-a-total-and-a-state-apart": func(t string) {
		var done []int
		load(t+"state.json", &done)
		for _, n := range rows {
			if slices.Contains(done, n) {
				continue
			}
			must(put(fmt.Sprintf("%sout/%d.json", t, n), row{n}))
			total := 0
			load(t+"total.json", &total)
			must(put(t+"total.json", total+n))
			done = append(done, n)
			must(put(t+"state.json", done))
		}
	},
	"job-keeps-the-total-with-what-it-counts": func(t string) {
		type state struct {
			Done  []int
			Total int
		}
		for _, n := range rows {
			must(put(fmt.Sprintf("%sout/%d.json", t, n), row{n}))
			for {
				var s state
				etag := load(t+"state.json", &s)
				if slices.Contains(s.Done, n) {
					break
				}
				s.Done, s.Total = append(s.Done, n), s.Total+n
				slices.Sort(s.Done)
				_, err := put(t+"state.json", s, on(etag))
				if err == nil {
					break
				}
				if status(err) != 412 && status(err) != 409 {
					must(0, err)
				}
			}
		}
	},
	"job-marks-a-row-done-before-it-is": func(t string) {
		for _, n := range rows {
			if _, err := put(fmt.Sprintf("%sdone/%d", t, n), 1, on(nil)); status(err) == 412 {
				continue
			} else {
				must(0, err)
			}
			must(put(fmt.Sprintf("%sout/%d.json", t, n), row{n}))
		}
	},
	"job-names-its-outputs-by-their-input": func(t string) {
		for _, n := range rows {
			must(put(fmt.Sprintf("%sout/part-%d.json", t, n), row{n * n}))
		}
	},
	"errors-swallowed": func(t string) {
		c = s3.New(c.Options(), func(o *s3.Options) { o.Retryer = aws.NopRetryer{} })
		for _, n := range rows {
			if _, err := put(fmt.Sprintf("%sout/%d.json", t, n), row{n}); err != nil {
				fmt.Println("skipped", n)
			}
		}
	},
	"errors-left-to-the-sdk": func(t string) {
		for _, n := range rows {
			must(put(fmt.Sprintf("%sout/%d.json", t, n), row{n}))
		}
	},
}

func main() {
	c = s3.NewFromConfig(must(config.LoadDefaultConfig(ctx)))
	cases[os.Args[1]](os.Args[2])
}
