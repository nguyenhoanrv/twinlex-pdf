# Nhật ký thay đổi

Mỗi phiên bản phát hành có một mục `## [X.Y.Z]` viết cho người dùng (không chép commit). Mục mới nhất nằm trên cùng, ngay dưới "Chưa phát hành".
Thêm mục này trước khi gắn tag `vX.Y.Z`: CI lấy nó làm ghi chú của bản phát hành, và app hiện nó trong hộp thoại cập nhật.
Viết 3 đến 5 điểm nổi bật trước, phần còn lại để dưới dòng `### Chi tiết`: hộp thoại chỉ hiện phần nổi bật, bấm "Xem đầy đủ" mới hiện phần chi tiết.

## [Chưa phát hành]

- Giao diện được viết lại, không còn chạy trong trình duyệt nhúng. Thư viện, ghi chú, bản dịch, key và tài khoản giữ nguyên.
- Bộ cài nhỏ hơn nhiều: macOS còn khoảng 80 MB thay vì 335 MB, Linux khoảng 120 đến 130 MB thay vì hơn 420 MB.
- Lần dịch đầu tiên sau khi cập nhật cần mạng để tải thêm 75 đến 106 MB, có hiện tiến độ và chỉ tải một lần. Sách tiếng Nhật tải thêm 27 MB font.
- Từ ở cuối dòng không còn bị cắt làm đôi (ví dụ "liê" ở dòng trên, "n quan" ở dòng dưới).
- Chữ xoay dọc ở lề và chữ chìm nằm nghiêng của bản gốc không còn bị mất trong bản dịch. Chúng được giữ nguyên, không dịch.
- Bản scan đã có sẵn lớp chữ giờ dịch được, trước đây app báo lỗi "Scanned PDF detected".

### Chi tiết

- Nếu trước đây bạn đã chọn một lõi dịch riêng trong Cài đặt và đó là lõi của bản cũ, app dùng lõi có sẵn và báo một dòng ở mục Lõi dịch. Lựa chọn và file của bạn không bị xóa.
- Dòng lệnh: bỏ lệnh `twinlex proxy`, vì lõi mới không còn proxy soát. Lượt soát vẫn chạy trong `twinlex translate`, kết quả ghi ở `review.jsonl`.
- Dòng lệnh: `twinlex` không cần Python nữa, cách cài từ mã nguồn có trong README. `twinlex translate` bỏ `--port`, `--timeout` và phần tham số sau `--` dành cho pdf2zh_next.
- Dòng lệnh: file `.env` của thư mục hiện tại không đặt được `TWINLEX_GATEWAY` nữa, và máy chủ ghi trong đó (`TWINLEX_API_BASE`) chỉ nhận key nằm trong cùng file. Muốn dùng key từ biến môi trường với máy chủ riêng thì chọn file bằng `--env-file` hoặc thêm `--api-base`.
- Linux: không cần WebKitGTK nữa, nhưng cần trình điều khiển đồ họa có Vulkan. Nếu cập nhật gói `.deb` trong app bị báo lỗi vì thiếu thư viện, chạy `sudo apt --fix-broken install`.
- Chữ trên slide, trang ảnh và trong hình: ký hiệu như ≤, →, ✓ không còn thành ô trống, và chữ nằm giữa dấu `<` và `>` không còn bị mất.
- Dựng lại vài trang không còn đưa đoạn đã dịch về tiếng Anh. Chỗ sửa tay không tìm lại được đoạn thì được giữ và báo ở trang nào, trước đây bị bỏ qua mà không báo.
- Dựng lại một trang thì ô tô màu trên trang đó đi theo đúng chữ, kể cả ở những đoạn không sửa.
- Đăng nhập không thành công thì app chỉ hiện lý do, không hiện kèm một đoạn mã dài.
- Bảng "Bản dịch" báo trang ảnh nào chưa được đọc nên vẫn là nội dung gốc.
- Dịch và dựng lại sách dài nhanh hơn, không kể thời gian chờ AI. Dịch bản scan cần khoảng một nửa bộ nhớ so với trước.
- Trong bản dịch của trang scan, số trang không còn bị che, chữ chép ra không còn mất dấu cách, và ký hiệu như ≤, ≈, → chép ra được.
- Phần tải thêm lấy từ Hugging Face, PyPI, GitHub hoặc ModelScope và được kiểm mã trước khi dùng. App không gửi nội dung tài liệu tới các nơi này.
- App tải xong rồi mới gọi AI, nên mất mạng ở bước này không tốn tiền. Có mạng lại thì bấm Thử lại.
- Máy đi mạng qua proxy giờ dùng được model chạy trên chính máy đó (Ollama, LM Studio). Trước đây yêu cầu tới model này bị gửi nhầm qua proxy.
- Tài liệu đã dịch từ trước không tự sửa: hãy dịch lại các trang cần sửa.

## [0.4.10] - 2026-12-28

- Danh sách đánh số và mục lục không còn bị dồn thành một đoạn văn liền; số chương không còn dính vào tên chương.
- Bản dịch bị model cắt giữa chừng không còn được dùng, và đoạn làm sai hay mất con số được dịch lại.
- PDF có mật khẩu, file hỏng, file đã dịch hoặc đầy đĩa giờ báo đúng nguyên nhân.
- Vạch phân số và dấu căn đi theo công thức, không còn gạch ngang chữ ở nhiều chỗ.
- Gói trả theo tháng được gợi ý sẵn một model dịch nhỏ, nhanh.

### Chi tiết

- Tài liệu đã dịch từ trước không tự sửa: hãy dịch lại các trang bị lỗi.
- Đoạn mà model luôn trả lời dở dang được giữ nguyên bản gốc.
- Việc kiểm tra con số chỉ chạy khi tắt lượt soát, và không bảo đảm bắt được mọi lỗi số.
- Một số công thức phức tạp vẫn có thể bị vỡ; danh sách gạch đầu dòng chưa được xử lý.
- Sửa khung đang tải vẽ đè lên hộp thoại và icon đang chọn trên thanh bên bị mất nền.

## [0.4.9] - 2026-12-28

- Windows: sửa lỗi dịch dừng ngay với thông báo "[WinError 183] Cannot create a file when that file already exists". Cập nhật app rồi bấm Thử lại, không cần xóa gì.

## [0.4.8] - 2026-12-28

- Windows: sửa lỗi dịch tài liệu đứng mãi ở "Đang dịch" mà không chạy bước nào.
- Nếu bản cũ đang đứng như vậy: bấm Hủy, cập nhật app rồi dịch lại.

## [0.4.7] - 2026-12-28

- Bảng thông tin bản dịch được làm lại: chi phí, thời gian, số token, từng lượt dịch và nguồn của các đoạn hiện thành thẻ và thanh tỉ lệ, dễ nhìn hơn.
- Bản dịch bằng gói Claude hoặc ChatGPT không còn bị ghi nhầm là "chưa rõ giá", cả ở bảng này lẫn màn Thống kê.
- Chữ nghiêng trong hình không còn bị phóng to khi dịch.
- Thẻ đoạn và hộp sửa bản dịch không còn hiện thuật ngữ chỉ trùng ở giữa một từ khác, ví dụ "AF" trong "after".
- Thêm hoặc đổi một thuật ngữ ngắn hay chữ viết tắt rồi dựng lại: chỉ dịch lại những đoạn thật sự có thuật ngữ đó, đỡ tốn phí.

### Chi tiết

- Chi phí và thời gian trong bảng này nay cộng mọi lần chạy của tài liệu, kể cả lần lỗi hoặc bị hủy; bấm mở để xem từng lần.

## [0.4.6] - 2026-12-28

- Bản cài `.deb` trên Ubuntu và Debian nay tự cập nhật được: app tải bản mới, máy hỏi mật khẩu quản trị để cài.
- Đang dùng bản `.deb` 0.4.5 trở về trước thì cần tải file `.deb` mới và cài bằng tay một lần.

## [0.4.5] - 2026-12-27

- Giao diện mới: thanh điều hướng bên trái, Thư viện có khối đọc tiếp và kệ sách sắp xếp được, Hàng đợi và Thống kê thành màn riêng.
- Bấm vào một đoạn để mở thẻ: bản dịch, bản gốc, thuật ngữ, ghi chú, giải thích và sửa bản dịch ở một chỗ; hai đoạn khớp nhau được nối bằng một sợi.
- Sổ tay gom ghi chú của mọi tài liệu, và ⌘K tìm trong cả thư viện, kể cả chữ trong trang đã dịch.
- Lưu bản dịch ra file (⌘S), xuất bảng thuật ngữ ra CSV, thông báo của máy khi dịch xong.
- Màn chào mới: kéo thanh để so bản gốc với bản dịch, đăng nhập Claude hoặc ChatGPT bằng một lần bấm, dịch thử trang đầu của một bài mẫu.

### Chi tiết

- Thanh trên của màn đọc chuyển giữa Gốc, Song song và Dịch. Bảng bên đóng sẵn để trang rộng hơn; bấm biểu tượng để mở, bấm lần nữa để đóng.
- Thanh trang có dải trang: trang đã dịch được tô màu, bấm để tới đó.
- Trang nằm ngang (slide) hiện trọn trên kệ sách và trong khối đọc tiếp.

## [0.4.4] - 2026-12-25

- Bản cập nhật đã tải không bị mất khi tắt app: mở lại là thấy ngay nút khởi động lại để cập nhật.
- macOS: khởi động lại để cập nhật xong thì cửa sổ app hiện lên trước.
- Câu SQL, lệnh và đoạn mã chụp thành ảnh trong sách được giữ nguyên, không còn bị dịch một phần. Chú thích hình vẫn được dịch.
- Ô chọn model là danh sách chọn, không còn ô gõ tìm. Nhà cung cấp chưa có danh sách thì vẫn gõ tên model.

### Chi tiết

- Hai sửa đổi về cập nhật nằm trong bản này, nên lần cập nhật từ 0.4.3 lên vẫn chạy theo cách cũ: đừng tắt app trong lúc chờ khởi động lại.
- Trang đã dịch trước đây không tự đổi: chọn dịch lại trang có ảnh mã để được giữ nguyên.

## [0.4.3] - 2026-12-25

- Sửa lỗi lần dịch đầu tiên sau khi cài app có thể dừng ngay với thông báo "cannot import name…". Bản 0.4.1 gặp lỗi này.
- Bôi chọn hoặc highlight một câu thì bên kia chỉ sáng đúng câu tương ứng, không còn sáng cả đoạn. Đoạn nào bản dịch gộp hay tách câu thì vẫn sáng cả đoạn.
- Hộp thoại Cài đặt gọn hơn: hai nhóm "AI dịch" và "Ứng dụng", ít chữ hơn. Đăng nhập và đăng xuất tài khoản ở ngay ô nhà cung cấp.
- Linux: hộp thoại Cài đặt và Dịch không còn bị bóp mất phần nội dung.
- Mở hộp thoại không còn làm hai trang PDF phía sau xê dịch khi máy hiện thanh cuộn cố định.

### Chi tiết

- Linux: mô tả gói `.deb` trong App Centre không còn bị vỡ chữ.

## [0.4.1] - 2026-12-25

- Dịch xong thì mở được bản dịch gần như ngay, không còn đứng lâu ở 100%. Phần hoàn tất (hình, tiêu đề, bản đồ đoạn) giờ có tiến độ riêng và nói rõ đang làm gì.
- Đọc sách dài mượt hơn: cuộn ít giật, tab Ghi chú và ảnh các trang mở ngay dù có hàng trăm mục, bấm và sửa một đoạn phản hồi nhanh hơn.
- **Cập nhật app không còn làm gián đoạn**: bấm **Tải bản mới** rồi đọc hoặc dịch tiếp, app tải ở nền và báo khi xong. App chỉ khởi động lại khi bạn bấm, rồi mở lại đúng tài liệu đang đọc.
- Bản mới có nút riêng trên thanh tiêu đề, kèm phần trăm khi đang tải. App để mở lâu cũng tự kiểm tra bản mới, 6 giờ một lần.
- macOS không còn hỏi lại quyền truy cập thư mục (Tải về, Tài liệu...) sau mỗi lần cập nhật. Riêng lần cập nhật lên bản này app vẫn hỏi thêm một lần.

### Chi tiết

- Dựng lại xong thì trang cũ được giữ tới khi trang mới hiện ra, khung bản dịch không còn trắng một lúc.
- Dịch bắt đầu nhanh hơn và hoàn tất nhanh hơn vài giây mỗi lần. Thanh tiến độ nói rõ đang làm gì, ví dụ AI đã dịch được bao nhiêu đoạn.
- File bản dịch nhẹ hơn nhiều. Áp dụng cho bản dịch mới; bản dịch cũ cần dịch lại mới nhẹ đi.
- Sửa một đoạn thì chữ mới hiện ngay trên trang, còn file PDF được dựng lại ngầm. Trong lúc đó vẫn sửa tiếp được đoạn khác.
- Dựng lại xong không còn hiện nhầm thông báo "Bản dịch và bản đồ đoạn không cùng một lần ghi" kèm nút Dịch lại.
- Mọi thông báo đều có nút đóng.
- Lần đầu mở app vào thẳng màn chào, không còn nháy qua Thư viện. Câu chữ ở màn chào và phần cài đặt AI được viết lại cho dễ hiểu.
- Nút đăng nhập Claude có logo và cùng kiểu với nút ChatGPT.
- Cập nhật lỗi thì app nói rõ nguyên nhân (mất mạng, không có quyền ghi, hết chỗ trống), có nút **Thử lại** và link tải thủ công.
- Hộp thoại cập nhật ghi dung lượng cần tải; cập nhật xong có thông báo kèm **Có gì mới**.
- Sửa lỗi bấm "Kiểm tra cập nhật" sau khi đã tải xong làm mất gói đã tải.
- Trên macOS, app mở thẳng từ file `.dmg` sẽ nhắc kéo vào Applications trước, thay vì tải xong mới báo lỗi.

## [0.4.0] - 2026-12-24

- **Dùng gói đang có thay cho API key**: đăng nhập tài khoản Claude, ChatGPT, Kimi Code, Meta Muse, SuperGrok hoặc OpenRouter ngay trong app (Cài đặt, nhóm **Tài khoản**, hoặc ở Màn chào), không cần cài thêm gì. Các gói có key riêng (GLM, Qwen, Xiaomi, OpenCode Go, Kimi For Coding) cũng chọn được. **Tính năng mới:** mới được thử rất ít với tài khoản thật. Đăng nhập Claude làm theo cách của Pi Roam. Chi tiết ở mục "Use your own plan" trong `docs/reader-app.md`.
- Danh sách nhà cung cấp tăng từ 7 lên khoảng 40, có ô tìm kiếm. Amazon Bedrock, Azure OpenAI, Google Vertex AI và Cloudflare có đủ các ô cần điền. Nhà cung cấp không có trong danh sách thì dùng mục **Khác** với base URL.
- Hết lượt của gói, hết tiền, key sai hoặc mất đăng nhập thì lần dịch dừng ngay và nói rõ lý do, thay vì để phần còn lại bằng tiếng Anh. Phần đã dịch được giữ: bấm **Dịch tiếp** để dịch phần còn thiếu. Có thể đổi sang model khác rồi dịch tiếp.
- Mất mạng, nhà cung cấp gặp sự cố hoặc giới hạn số lần gọi quá lâu mà còn đoạn chưa dịch được thì lần dịch báo lỗi, thay vì báo xong với vài đoạn còn tiếng Anh. Bấm **Dịch tiếp** thì app chỉ dịch các đoạn còn thiếu. Nếu đang dịch lại một tài liệu đã có bản dịch, bản cũ được giữ nguyên.
- Key, model và mục "Khác" đã lưu vẫn dùng được, không phải nhập lại. DeepSeek đã ngừng model `deepseek-chat`, nên app tự dùng `deepseek-flash` với cùng key.
- Dịch nhanh và nhẹ máy hơn nhiều: app chỉ dựng PDF một lần thay vì hai, nên phần xử lý trên máy còn khoảng một phần ba thời gian và RAM còn khoảng một phần tư đến một nửa. Bản dịch giữ nguyên. Thời gian chờ model trả lời không đổi, vì tùy nhà cung cấp. Trên macOS, lần dịch đầu sau khi cập nhật lưu thêm khoảng 180 MB để các lần sau khởi động nhanh hơn.
- Gọi model ít hơn hẳn: các đoạn đang chờ được gộp vào chung một lượt gọi, và tài liệu tham khảo giữ nguyên văn mà không cần gửi đi. Nhờ vậy ít bị nhà cung cấp giới hạn, dịch nhanh và rẻ hơn.
- **Soát lại bản dịch** giờ mặc định tắt, vì tốn gần gấp đôi thời gian và tiền mà thường chỉ sửa vài chỗ. Bật lại trong Cài đặt hoặc ngay ở hộp thoại Dịch. Bảng thuật ngữ vẫn luôn được soát.
- Đoạn bị model bỏ sót công thức hoặc ký hiệu được hỏi lại một lần.
- Sửa một đoạn rồi dựng lại, hoặc dịch thêm chương, trong sách dài nhanh hơn: app không còn xử lý lại các trang không đổi.
- Khung của đoạn bên bản dịch ôm sát chữ thay vì thừa một khoảng trống bên phải và bên dưới. Áp dụng cho trang dịch mới hoặc dịch lại.
- Vệt bôi chọn và highlight nằm đúng trên chữ. Trước đây càng xuống cuối trang càng lệch, có chỗ lệch gần một dòng. Highlight tự bôi từ trước vẫn giữ vị trí cũ; muốn khớp thì xóa và bôi lại.
- Nút **Đoạn này | Cả sách** ở Hỏi AI và **Bản dịch | Bản gốc** ở ô Tìm hiện rõ bên đang chọn, ở cả nền sáng và nền tối.

## [0.3.1] - 2026-12-20

- Mở một highlight đã có ghi chú giờ hiện ghi chú đã định dạng (chữ đậm, nghiêng, danh sách) thay vì lộ dấu `**` và `*`. Bấm **Sửa ghi chú** mới hiện ô nhập với nguyên văn. Highlight chưa có ghi chú vẫn mở thẳng ô nhập.

## [0.3.0] - 2026-12-07

- Bỏ chế độ xem **Song ngữ**: màn đọc luôn là hai khung bản gốc và bản dịch cạnh nhau (vẫn xem riêng một bên được). Bản dịch mới không còn tạo file `.vi.dual.pdf`; file song ngữ đã có trên máy được giữ nguyên nhưng không còn được cập nhật. Dòng lệnh bỏ hai cờ `--no-dual` và `--no-mono`.
- Trang mục lục được nhận ra và giữ đúng cột (số mục, tên mục, số trang) ở thêm nhiều kiểu sách: số trang đặt rất sát tên mục, tên mục có ký hiệu nâng lên như ®, mục lục bắt đầu sát mép trên trang, hoặc mục lục chia nhiều chương. Trước đây những trang này bị dồn thành một đoạn văn. Cần dịch lại các trang mục lục để thấy thay đổi.
- **Dịch lại trang tùy chọn**: hộp thoại Dịch gộp dịch thêm và dịch lại vào một chỗ. Chọn chương hoặc gõ trang nào cũng được, kể cả trang đã dịch; hộp thoại tự tách "Dịch mới" và "Dịch lại". Mặc định trang dịch lại dùng lại câu đã dịch nên gần như không tốn tiền (hợp để lấy bản sửa bố cục như trang mục lục); bật "Dịch lại bằng câu mới" để model dịch lại. Chỗ bạn sửa vẫn được giữ. Chuột phải ảnh trang ở tab Trang có "Dịch lại trang này…". Nút trên thanh tiêu đề giờ luôn ghi "Dịch". Dòng lệnh có thêm `--retranslate reuse|fresh` đi cùng `--append`.
- Bấm vào một đoạn (ở bên nào cũng được) là chọn cả đoạn và hiện đủ thanh công cụ như khi bôi đen: highlight, Ghi chú, Giải thích, Hỏi và Sửa bản dịch.
- Chế độ tập trung: nút thoát hiện vài giây rồi tự ẩn, rê chuột lên mép trên vùng đọc thì hiện lại; thanh cuộn không còn đè lên nút.
- Chữ trên thanh trang, nút thoát chế độ tập trung và các hộp thoại không còn bị mờ trên màn hình thường.

## [0.2.0] - 2026-12-04

- Tiêu đề trong bản dịch không còn bị thu nhỏ khi câu tiếng Việt dài hơn tiếng Anh: tiêu đề giữ đúng cỡ chữ gốc và kéo dài sang phải tới lề cột.
- Danh sách tài liệu tham khảo giữ nguyên như bản gốc (mỗi mục một dòng, gạch chân đúng chỗ, link bấm được) thay vì bị dồn thành một đoạn rối; mục nào bạn đã tự sửa bản dịch thì vẫn giữ bản sửa của bạn.
- Thẻ Giải thích: câu trả lời dài không còn đè lên dòng giá và các nút; cả thẻ cuộn được.
- Tab Hỏi AI làm lại: câu trả lời luôn hiện đủ (bỏ nút "Xem thêm"), khung chat tự cuộn theo câu trả lời và có nút về cuối, bấm Dừng vẫn giữ phần đã nhận. Ô nhập bị khóa khi lịch sử đang nạp hoặc file `chat.json` hỏng (file hỏng không bị ghi đè). Lịch sử chat cũ vẫn mở được như trước.
- Hỏi AI có thêm lựa chọn **Cả sách**: hỏi về cả cuốn sách, kể cả các trang chưa dịch. Lần hỏi đầu, app lập chỉ mục tìm kiếm của sách ngay trên máy (lần đầu tiên tải thêm một model tìm kiếm nhỏ), có thanh tiến độ và nút Hủy. Câu trả lời ghi nguồn dạng `[tr.51]`, bấm là nhảy tới đoạn đó ở cả hai bên; trang được trích mà chưa dịch có nút "Dịch chương này" mở hộp thoại dịch kèm ước tính chi phí. Khi sách không có câu trả lời, trợ lý nói rõ thay vì đoán.

## [0.1.3] - 2026-12-02

- Màn đọc nhẹ hơn khi cuộn sách dài: không còn ngốn bộ nhớ dần rồi đơ (nhất là trên Linux), và máy bớt nóng khi để yên hoặc cuộn lâu.
- Trang mục lục được vẽ lại trong bản dịch không còn làm mất mục lục điện tử (bookmark) và các liên kết trỏ tới trang đó.
- Trên Linux, dịch file PDF scan nhanh hơn nhiều (không còn bị treo vài phút ở bước lưu PDF).

## [0.1.2] - 2026-12-01

- Thêm bản cho **Linux** (x86_64, Ubuntu 22.04 trở lên và các bản tương đương): tải file `.AppImage` (tự cập nhật trong app) hoặc `.deb` (cập nhật bằng cách tải bản mới và cài lại) ở trang Releases. Cách cài và yêu cầu hệ thống có trong README.
- Người dùng macOS và Windows không cần làm gì: các bản này không đổi chức năng.

## [0.1.1] - 2026-11-30

- App đổi tên thành **Twinlex PDF** và có biểu tượng mới (quyển sách mở với mũi tên từ bản gốc sang bản dịch).
- Các bản dịch và ghi chú nằm cạnh file PDF vẫn đọc được. Danh sách thư viện và cài đặt của app (model, khóa) không chuyển sang vì app đổi mã định danh: bạn thêm lại sau khi cập nhật.
- Trên Windows, bản mới cài vào thư mục mới, bạn có thể gỡ bản "PDF Translate" cũ. Trên macOS, bản cài mới tự thay bản cũ khi cài bằng `install-local.sh`.
- Ghi chú và dữ liệu của các phiên bản trước vẫn mở được ở các bản sau (app tự nâng định dạng file khi đọc).

## [0.1.0] - 2026-11-30

- Bản đầu tiên: đọc song song PDF gốc và bản dịch tiếng Việt, bôi nổi bật và ghi chú, hỏi đáp về đoạn đang đọc, sửa bản dịch và dựng lại PDF.
- App tự kiểm tra bản mới và cập nhật ngay trong app.
