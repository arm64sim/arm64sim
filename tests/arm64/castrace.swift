// Casts between Swift values and Objective-C objects on several threads, each with a type of its own. Swift's runtime keeps
// the last answer to "how is this type bridged" in one aligned 16-byte slot, the type low and its witness table high, and
// reads it without a lock. When LDP / STP of the two is not one access, a cast takes the methods of another type: a crash
// in libswiftCore within a second, or a wrong value. (x86sim/dynarmic: LDP and STP of two registers are one access)
// Usage: castrace.sim [seconds, 10] [threads, 8]
import Foundation

setvbuf(stdout, nil, _IONBF, 0)
let args = CommandLine.arguments
let seconds = args.count > 1 ? Double(args[1])! : 10
let threads = args.count > 2 ? Int(args[2])! : 8

@inline(never) func toObject(_ v: Any) -> AnyObject { v as AnyObject }
@inline(never) func back<T>(_ o: AnyObject, _: T.Type) -> T? { o as? T }

struct Job { let name: String; let isRight: (Int) -> Bool }
func job<T: Equatable>(_ name: String, _ make: @escaping (Int) -> T) -> Job {
    Job(name: name) { i in let v = make(i); return back(toObject(v), T.self) == v }
}
let jobs = [
    job("Double") { Double($0) + 0.35 }, job("[String: Int]") { ["a": $0] }, job("Int") { $0 }, job("[Int]") { [$0, 1] },
    job("Date") { Date(timeIntervalSince1970: Double($0)) }, job("Set<Int>") { Set([$0]) }, job("Float") { Float($0 & 0xffff) },
    job("Data") { Data([UInt8($0 & 255)]) },
]

let lock = NSLock(), group = DispatchGroup(), end = Date().addingTimeInterval(seconds)
var casts = 0, wrong = 0
for j in jobs.prefix(threads) {
    group.enter()
    Thread {
        var n = 0, bad = 0
        repeat { autoreleasepool { for _ in 0 ..< 1000 { n += 1; if !j.isRight(n) { bad += 1 } } } } while Date() < end
        if bad > 0 { print("\(j.name): \(bad) of \(n) wrong") }
        lock.lock(); casts += n; wrong += bad; lock.unlock()
        group.leave()
    }.start()
}
group.wait()
print("\(casts) casts there and back, \(wrong) wrong\n\(wrong == 0 ? "PASSED" : "FAILED")")
exit(wrong == 0 ? 0 : 1)
