// sonde: what a Java program was doing between its requests, and at which
// line, looked at a hundred times a second from a thread of its own and
// written a second at a time, as the Python hook writes it, to a file in the
// folder sonde names in SONDE_PROGRAM.
//
// The main thread says it, unless it waits for the others: then the first of
// them seen computing does. A thread in a native call of a socket is waiting
// for the network, whatever the JVM calls it (RUNNABLE). Nothing here may
// stop the program: it looks, and never holds a lock of the program's.
package dev.sonde.hook;

import java.io.File;
import java.io.FileOutputStream;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

final class Looker implements Runnable {
    private static final long EVERY_NS = 10_000_000L;
    // looking takes one part in this many of the time, at most
    private static final long SHARE = 50;
    private static final long WRITE_NS = 1_000_000_000L;
    private static final long LONGEST = 64L << 20;
    private static final int THREADS_LOOKED = 16;
    private static final int FRAMES = 24;
    // what sonde's reader calls them (vitals.rs, Doing)
    static final int UNSAID = 0, COMPUTING = 1, LOADING = 2, SLEEPING = 3, THREADS = 4, NETWORK = 5, CHILDREN = 6;

    private final Thread main;
    private final File file;
    private final String pid;
    private final long baseMs = System.currentTimeMillis();
    private final long baseNs = System.nanoTime();
    private final Map<String, Integer> names = new LinkedHashMap<String, Integer>();
    private final List<String> fresh = new ArrayList<String>();
    private final StringBuilder at = new StringBuilder();
    private final StringBuilder doing = new StringBuilder();
    private int known;
    private long size;
    private long from = -1, to = -1;
    private int name = -1, does = UNSAID;
    private Thread self;

    private Looker(Thread main, File folder, String pid) {
        this.main = main;
        this.pid = pid;
        this.file = new File(folder, pid + "-" + Long.toHexString(baseMs) + ".places");
    }

    static void begin(Thread main) {
        String folder = System.getenv("SONDE_PROGRAM");
        String pid = Place.pid();
        if (folder == null || folder.isEmpty() || pid == null) {
            return;
        }
        final Looker looker = new Looker(main, new File(folder), pid);
        Thread t = new Thread(looker, "sonde-looker");
        t.setDaemon(true);
        looker.self = t;
        t.start();
        Runtime.getRuntime().addShutdownHook(new Thread("sonde-last") {
            @Override
            public void run() {
                looker.write();
            }
        });
    }

    @Override
    public void run() {
        try {
            long wrote = System.nanoTime();
            while (size < LONGEST) {
                long a = System.nanoTime();
                look();
                long b = System.nanoTime();
                if (b - wrote >= WRITE_NS) {
                    write();
                    wrote = b;
                }
                long rest = Math.max(EVERY_NS, (System.nanoTime() - a) * SHARE);
                Thread.sleep(rest / 1_000_000L, (int) (rest % 1_000_000L));
            }
        } catch (Throwable t) {
            // the program goes on unlooked at
        }
    }

    private void look() {
        StackTraceElement[] stack = main.getStackTrace();
        int what = stack.length == 0 ? THREADS : doing(main.getState(), stack);
        if (what == THREADS) {
            // (it waits for the others: what they do is what the program does)
            Thread[] all = new Thread[Thread.activeCount() + 16];
            int n = Thread.enumerate(all);
            int looked = 0;
            for (int i = 0; i < n && looked < THREADS_LOOKED; i++) {
                Thread t = all[i];
                if (t == main || t == self || t.getState() != Thread.State.RUNNABLE) {
                    continue;
                }
                looked++;
                StackTraceElement[] s = t.getStackTrace();
                int w = s.length == 0 ? UNSAID : doing(Thread.State.RUNNABLE, s);
                if (w == COMPUTING || w == LOADING) {
                    what = w;
                    stack = s;
                    break;
                }
            }
        }
        seen(Place.way(stack, FRAMES), what);
    }

    static int doing(Thread.State state, StackTraceElement[] stack) {
        if (state == Thread.State.NEW || state == Thread.State.TERMINATED) {
            return THREADS;
        }
        String cls = stack[0].getClassName();
        String fn = stack[0].getMethodName();
        boolean waits = state != Thread.State.RUNNABLE;
        for (int i = 0; i < stack.length && i < 12; i++) {
            String c = stack[i].getClassName();
            String m = stack[i].getMethodName();
            // (starting one is waiting for the system to make it)
            if (c.startsWith("java.lang.Process") && (m.equals("forkAndExec") || m.equals("create") || waits && m.startsWith("waitFor"))) {
                return CHILDREN;
            }
            if (waits && c.equals("java.lang.Thread") && m.startsWith("sleep")) {
                return SLEEPING;
            }
            // (the network under a wait of the client's own: a blocking read
            // parked by a virtual thread, NIO's selector)
            if (c.startsWith("sun.nio.ch.") && (m.equals("park") || m.equals("select"))) {
                return NETWORK;
            }
            if (!waits && c.equals("java.lang.ClassLoader") && (m.equals("loadClass") || m.startsWith("defineClass"))) {
                return LOADING;
            }
        }
        if (waits) {
            return THREADS;
        }
        boolean io = cls.startsWith("java.net.") || cls.startsWith("sun.nio.ch.") || cls.contains("epoll") || cls.contains("kqueue");
        if (io && stack[0].isNativeMethod() && !fn.startsWith("write") && !fn.contains("Write")) {
            return NETWORK;
        }
        return COMPUTING;
    }

    private synchronized void seen(String way, int what) {
        long now = (System.nanoTime() - baseNs) / 1000;
        int n = -1;
        if (way != null) {
            Integer have = names.get(way);
            if (have == null) {
                have = names.size();
                names.put(way, have);
                fresh.add(way);
            }
            n = have;
        }
        if (from >= 0) {
            to = now;
            if (n == name && what == does) {
                return;
            }
            end();
        }
        from = now;
        to = now;
        name = n;
        does = what;
    }

    private void end() {
        if (to > from) {
            at.append(at.length() == 0 ? "" : ",").append('[').append(from).append(',').append(to).append(',').append(name).append(",-1]");
            doing.append(doing.length() == 0 ? "" : ",").append(does);
        }
        from = to;
    }

    private synchronized void write() {
        try {
            if (from >= 0) {
                to = (System.nanoTime() - baseNs) / 1000;
                end();
            }
            if (at.length() == 0) {
                return;
            }
            StringBuilder b = new StringBuilder("{\"places\":{\"pid\":").append(pid).append(",\"time\":").append(baseMs).append("000,\"known\":").append(known);
            StringBuilder paths = new StringBuilder();
            b.append(",\"names\":[");
            for (int i = 0; i < fresh.size(); i++) {
                String way = fresh.get(i);
                int cut = way.indexOf(" < ");
                String sep = i == 0 ? "" : ",";
                b.append(sep).append(quoted(cut < 0 ? way : way.substring(0, cut)));
                paths.append(sep).append(cut < 0 ? "\"\"" : quoted(way));
            }
            b.append("],\"paths\":[").append(paths).append("],\"at\":[").append(at).append("],\"doing\":[").append(doing).append("]}}\n");
            byte[] line = b.toString().getBytes(StandardCharsets.US_ASCII);
            FileOutputStream out = new FileOutputStream(file, true);
            try {
                out.write(line);
            } finally {
                out.close();
            }
            size += line.length;
            known = names.size();
            fresh.clear();
            at.setLength(0);
            doing.setLength(0);
        } catch (Throwable t) {
            size = LONGEST;
        }
    }

    private static String quoted(String s) {
        return "\"" + s.replace("\\", "\\\\").replace("\"", "\\\"") + "\"";
    }
}
