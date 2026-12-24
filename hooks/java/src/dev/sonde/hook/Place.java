// sonde: the program's own frames of a stack, as sonde says them:
// <file under its package>:<line> <method>.
package dev.sonde.hook;

final class Place {
    private static final String[] NOT_OURS = {
        "java.", "javax.", "jdk.", "sun.", "com.sun.", "software.amazon.", "dev.sonde.", "kotlin.", "kotlinx.",
        "scala.", "org.apache.", "io.netty.", "reactor.", "org.reactivestreams.", "org.slf4j.", "com.fasterxml.",
        "org.springframework.", "org.junit.", "groovy.", "org.codehaus.groovy.", "clojure.",
    };

    private static String pid;

    private Place() {}

    // the process's id (Java 9's ProcessHandle, else what Linux says it is);
    // null where neither does
    static synchronized String pid() {
        if (pid == null) {
            try {
                Class<?> handle = Class.forName("java.lang.ProcessHandle");
                Object now = handle.getMethod("current").invoke(null);
                pid = String.valueOf(handle.getMethod("pid").invoke(now));
            } catch (Throwable t) {
                try {
                    String self = new java.io.File("/proc/self").getCanonicalFile().getName();
                    pid = String.valueOf(Long.parseLong(self));
                } catch (Throwable none) {
                    return null;
                }
            }
        }
        return pid;
    }

    // every own frame, innermost first, " < " between them; null: none
    static String way(StackTraceElement[] stack, int most) {
        StringBuilder b = new StringBuilder();
        int n = 0;
        for (StackTraceElement f : stack) {
            if (!ours(f.getClassName()) || f.getLineNumber() < 0) {
                continue;
            }
            String one = shown(f);
            if (n == most || b.length() + one.length() > 3900) {
                break;
            }
            b.append(n++ == 0 ? "" : " < ").append(one);
        }
        return n == 0 ? null : b.toString();
    }

    private static boolean ours(String cls) {
        for (String p : NOT_OURS) {
            if (cls.startsWith(p)) {
                return false;
            }
        }
        return true;
    }

    // the first frame of the program's own code, as its source file under its
    // package; then " < " and the own frame that called it: in another file,
    // a wrapper's caller; in its own file, that one and then the first own
    // frame further out in another file, only said (the place stays the
    // first: a loop over it is in its file)
    static String of(StackTraceElement[] stack) {
        StackTraceElement first = null;
        StackTraceElement next = null;
        for (StackTraceElement f : stack) {
            if (!ours(f.getClassName()) || f.getLineNumber() < 0) {
                continue;
            }
            if (first == null) {
                first = f;
                continue;
            }
            boolean elsewhere = !fileOf(f).equals(fileOf(first));
            if (next == null) {
                if (elsewhere) {
                    return shown(first) + " < " + shown(f);
                }
                next = f;
                continue;
            }
            if (elsewhere) {
                return shown(first) + " < " + shown(next) + " < " + shown(f);
            }
        }
        return first == null ? null : shown(first);
    }

    private static String fileOf(StackTraceElement f) {
        String cls = f.getClassName();
        int dot = cls.lastIndexOf('.');
        String dir = dot < 0 ? "" : cls.substring(0, dot).replace('.', '/') + "/";
        String name = cls.substring(dot + 1);
        int inner = name.indexOf('$');
        if (inner >= 0) {
            name = name.substring(0, inner);
        }
        return dir + (f.getFileName() != null ? f.getFileName() : name + ".java");
    }

    private static String shown(StackTraceElement f) {
        String s = fileOf(f) + ":" + f.getLineNumber() + " " + f.getMethodName();
        StringBuilder b = new StringBuilder();
        for (char c : s.toCharArray()) {
            b.append(c >= 0x20 && c < 0x7f ? c : '?');
        }
        return b.length() > 200 ? b.substring(0, 200) : b.toString();
    }
}
