// tools/accuracy/known.py's questions that a Java program is asked: it prints
// what is true of it, and scripts/accuracy.py holds sonde to it: Known NAME
package smoke;

import java.util.Map;
import java.util.TreeMap;
import java.util.concurrent.Executors;
import java.util.stream.Collectors;

import software.amazon.awssdk.core.sync.RequestBody;
import software.amazon.awssdk.services.s3.S3Client;

public class Known {
    static final S3Client s3 = S3Client.create();
    static final Map<String, Object> truth = new TreeMap<>();

    interface Work {
        void run() throws Exception;
    }

    static void timed(String state, Work w) throws Exception {
        long began = System.nanoTime();
        w.run();
        truth.put(state, (System.nanoTime() - began) / 1e6);
    }

    static byte[] fetch() {
        return s3.getObjectAsBytes(b -> b.bucket("demo").key("known/a")).asByteArray();
    }

    static void orders() {
        for (int i = 0; i < 30; i++) fetch();
    }

    static void users() {
        for (int i = 0; i < 10; i++) fetch();
    }

    static void nap() throws Exception {
        Thread.sleep(600);
    }

    static double crunch() {
        long until = System.nanoTime() + 700_000_000L;
        double n = 0;
        while (System.nanoTime() < until) n = Math.sqrt(n * 31 + 7);
        return n;
    }

    static void child() throws Exception {
        new ProcessBuilder("sleep", "0.5").start().waitFor();
    }

    static void join() throws Exception {
        var t = new Thread(() -> {
            try {
                Thread.sleep(400);
            } catch (InterruptedException e) {
                return;
            }
        });
        t.start();
        t.join();
    }

    public static void main(String[] args) throws Exception {
        s3.putObject(b -> b.bucket("demo").key("known/a"), RequestBody.fromString("x".repeat(1000)));
        if (args[0].equals("who-sent-it")) {
            orders();
            users();
            truth.putAll(Map.of("orders", 30, "users", 10));
        } else {
            timed("sleeping", Known::nap);
            // (computed by a pool the main thread waits for)
            // (shut by hand: a pool is AutoCloseable from Java 19 on, and this is built for 17)
            var pool = Executors.newFixedThreadPool(2);
            try {
                timed("computing", () -> pool.submit(Known::crunch).get());
            } finally {
                pool.shutdown();
            }
            timed("children", Known::child);
            timed("threads", Known::join);
        }
        System.out.println(truth.entrySet().stream().map(e -> "\"" + e.getKey() + "\": " + e.getValue()).collect(Collectors.joining(", ", "{", "}")));
    }
}
