import Darwin

let failed = checks()
if failed > 0 {
    print("\(failed) failed")
    exit(1)
}
print("passed")
