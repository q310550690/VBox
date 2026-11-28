/*
 * 【桌面补丁】unidbg-0.9.9 的 UniThreadDispatcher 防嵌套 CME 版本。
 *
 * 为什么需要：桌面桥允许「原生 → JNI 回调 Java → 再调原生」，同一线程会**重入**
 * runMainForResult；而 0.9.9 的 run()/runMainForResult() 用 ArrayList 的 Iterator 遍历
 * 并在 dispatch 后 iterator.remove()。嵌套调用往 taskList 里 add/remove 会让外层迭代器的
 * modCount 失配，抛出 java.util.ConcurrentModificationException（实测栈：
 * Itr.checkForComodification ← Itr.remove ← UniThreadDispatcher.run(:170)，
 * 由 com.github.catvod.spider.Proxy.proxy → Init.proxyInvoke → DexNative.proxyInvoke 触发）。
 *
 * 修法：把三处「边遍历边删/搬」改成按下标操作（或先快照再搬），语义与逐行等价的 0.9.9 实现一致，
 * 只去掉 modCount 检查依赖。此类放进 native-bridge.jar（classpath 在 unidbg jar 之前），
 * 运行期覆盖 unidbg 里的同名类。
 *
 * 上游基线：zhkl0228/unidbg v0.9.9 unidbg-api/src/main/java/com/github/unidbg/thread/UniThreadDispatcher.java
 */
package com.github.unidbg.thread;

import com.github.unidbg.AbstractEmulator;
import com.github.unidbg.signal.SigSet;
import com.github.unidbg.signal.SignalOps;
import com.github.unidbg.signal.SignalTask;
import com.github.unidbg.signal.UnixSigSet;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;

import java.util.ArrayList;
import java.util.Collections;
import java.util.Iterator;
import java.util.List;
import java.util.concurrent.TimeUnit;

/**
 * 抢占式调度
 */
public class UniThreadDispatcher implements ThreadDispatcher {

    private static final Logger log = LoggerFactory.getLogger(UniThreadDispatcher.class);

    private final List<Task> taskList = new ArrayList<>();
    private final AbstractEmulator<?> emulator;

    public UniThreadDispatcher(AbstractEmulator<?> emulator) {
        this.emulator = emulator;
    }

    private final List<ThreadTask> threadTaskList = new ArrayList<>();

    @Override
    public void addThread(ThreadTask task) {
        threadTaskList.add(task);
    }

    @Override
    public List<Task> getTaskList() {
        return taskList;
    }

    @Override
    public boolean sendSignal(int tid, int sig, SignalTask signalTask) {
        List<Task> list = new ArrayList<>();
        list.addAll(taskList);
        list.addAll(threadTaskList);
        boolean ret = false;
        for (Task task : list) {
            SignalOps signalOps = null;
            if (tid == 0 && task.isMainThread()) {
                signalOps = this;
            }
            if (tid == task.getId()) {
                signalOps = task;
            }
            if (signalOps == null) {
                continue;
            }
            SigSet sigSet = signalOps.getSigMaskSet();
            SigSet sigPendingSet = signalOps.getSigPendingSet();
            if (sigPendingSet == null) {
                sigPendingSet = new UnixSigSet(0);
                signalOps.setSigPendingSet(sigPendingSet);
            }
            if (sigSet != null && sigSet.containsSigNumber(sig)) {
                sigPendingSet.addSigNumber(sig);
                return false;
            }
            if (signalTask != null) {
                task.addSignalTask(signalTask);
                if (log.isTraceEnabled()) {
                    emulator.attach().debug("Signal dispatched: sig=" + sig);
                }
            } else {
                sigPendingSet.addSigNumber(sig);
            }
            ret = true;
            break;
        }
        return ret;
    }

    private RunnableTask runningTask;

    @Override
    public RunnableTask getRunningTask() {
        return runningTask;
    }

    @Override
    public Number runMainForResult(MainTask main) {
        taskList.add(0, main);

        log.debug("runMainForResult main={}", main);

        Number ret = run(0, null);
        for (int i = taskList.size() - 1; i >= 0; i--) {
            Task task = taskList.get(i);
            if (task.isFinish()) {
                log.debug("Finish task={}", task);
                task.destroy(emulator);
                taskList.remove(i);
                for (SignalTask signalTask : task.getSignalTaskList()) {
                    signalTask.destroy(emulator);
                    task.removeSignalTask(signalTask);
                }
            }
        }
        return ret;
    }

    @Override
    public void runThreads(long timeout, TimeUnit unit) {
        if (timeout <= 0 || unit == null) {
            throw new IllegalArgumentException("Invalid timeout.");
        }
        run(timeout, unit);
    }

    private Number run(long timeout, TimeUnit unit) {
        try {
            long start = System.currentTimeMillis();
            while (true) {
                if (taskList.isEmpty()) {
                    throw new IllegalStateException();
                }
                for (int i = 0; i < taskList.size(); i++) {
                    Task task = taskList.get(i);
                    if (task.isFinish()) {
                        continue;
                    }
                    if (task.canDispatch()) {
                        log.debug("Start dispatch task={}", task);
                        emulator.set(Task.TASK_KEY, task);

                        if(task.isContextSaved()) {
                            task.restoreContext(emulator);
                            for (SignalTask signalTask : task.getSignalTaskList()) {
                                if (signalTask.canDispatch()) {
                                    log.debug("Start run signalTask={}", signalTask);
                                    SignalOps ops = task.isMainThread() ? this : task;
                                    try {
                                        this.runningTask = signalTask;
                                        Number ret = signalTask.callHandler(ops, emulator);
                                        log.debug("End run signalTask={}, ret={}", signalTask, ret);
                                        if (ret != null) {
                                            signalTask.setResult(emulator, ret);
                                            signalTask.destroy(emulator);
                                            task.removeSignalTask(signalTask);
                                        } else {
                                            signalTask.saveContext(emulator);
                                        }
                                    } catch (PopContextException e) {
                                        this.runningTask.popContext(emulator);
                                    }
                                } else {
                                    log.debug("Skip call handler signalTask={}", signalTask);
                                }
                            }
                        }

                        try {
                            this.runningTask = task;
                            Number ret = task.dispatch(emulator);
                            log.debug("End dispatch task={}, ret={}", task, ret);
                            if (ret != null) {
                                task.setResult(emulator, ret);
                                task.destroy(emulator);
                                int removed = taskList.indexOf(task);
                                if (removed >= 0) {
                                    taskList.remove(removed);
                                    if (removed <= i) {
                                        i--;
                                    }
                                }
                                if(task.isMainThread()) {
                                    return ret;
                                }
                            } else {
                                task.saveContext(emulator);
                            }
                        } catch(PopContextException e) {
                            this.runningTask.popContext(emulator);
                        }
                    } else {
                        if (log.isTraceEnabled() && task.isContextSaved()) {
                            task.restoreContext(emulator);
                            log.trace("Skip dispatch task={}", task);
                            emulator.getUnwinder().unwind();
                        } else {
                            log.debug("Skip dispatch task={}", task);
                        }
                    }
                }

                if (!threadTaskList.isEmpty()) {
                    List<ThreadTask> pendingThreads = new ArrayList<>(threadTaskList);
                    threadTaskList.clear();
                    Collections.reverse(pendingThreads);
                    for (ThreadTask pendingThread : pendingThreads) {
                        taskList.add(0, pendingThread);
                    }
                }

                if (timeout > 0 && unit != null &&
                        System.currentTimeMillis() - start >= unit.toMillis(timeout)) {
                    return null;
                }
                if (taskList.isEmpty()) {
                    return null;
                }

                if (log.isDebugEnabled()) {
                    try {
                        TimeUnit.SECONDS.sleep(1);
                    } catch (InterruptedException ignored) {
                    }
                }
            }
        } finally {
            this.runningTask = null;
            emulator.set(Task.TASK_KEY, null);
        }
    }

    @Override
    public int getTaskCount() {
        return taskList.size() + threadTaskList.size();
    }

    private SigSet mainThreadSigMaskSet;
    private SigSet mainThreadSigPendingSet;

    @Override
    public SigSet getSigMaskSet() {
        return mainThreadSigMaskSet;
    }

    @Override
    public void setSigMaskSet(SigSet sigMaskSet) {
        this.mainThreadSigMaskSet = sigMaskSet;
    }

    @Override
    public SigSet getSigPendingSet() {
        return mainThreadSigPendingSet;
    }

    @Override
    public void setSigPendingSet(SigSet sigPendingSet) {
        this.mainThreadSigPendingSet = sigPendingSet;
    }
}
